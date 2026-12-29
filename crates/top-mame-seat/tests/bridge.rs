// SPDX-License-Identifier: MPL-2.0
//! Media-free tests of the child process, the core contract and the bench.
#![cfg(all(unix, target_endian = "little"))]

use std::{collections::BTreeMap, path::Path, time::Duration};

use top_host_api::{
    AudioSink, ControlError, CoreSession, Effect, EffectSink, EnhancementClass, EventError,
    ExecutionPhase, ExecutionProfile, FrameOutputs, HostEvent, HostEventKind, IntegrityClaim,
    PcmBatch, PixelFormat, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext,
    StateError, StateSink, StateSource, StateToken, Time, VideoOut, entry_list, refused_class,
};
use top_mame_seat::{Binding, Fault, FrameTransform, Launch, MameSession, Rotation, Speaker};
use top_workbench::{
    Bench, BenchEvent, BenchHost, BenchStatus, HostSample, InputRouter, Instant, Route, Seat,
    SeatFault, SeatImage, SeatIndex, SeatOutputs, SeatSink, TurnBound, TurnEnd, TurnOutcome,
};

const RUN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const SAME: StateContext = StateContext::SameInstance;

fn launch(mode: &str) -> Launch {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mono = Speaker {
        tag: ":mono".into(),
        channel: 0,
    };
    Launch {
        executable: root.join("tests/peer.py"),
        rom_path: root.to_owned(),
        system: mode.into(),
        media_digest: [1; 32],
        options_digest: [2; 32],
        law_digest: [3; 16],
        bindings: vec![
            Binding {
                port: 0,
                button: 2,
                tag: ":SYSTEM".into(),
                mask: 1,
                token: "COIN1".into(),
            },
            Binding {
                port: 1,
                button: 8,
                tag: ":P2".into(),
                mask: 128,
                token: "P2_BUTTON1".into(),
            },
        ],
        speakers: [mono.clone(), mono],
        timeout: Duration::from_secs(5),
        media: BTreeMap::new(),
        slots: BTreeMap::new(),
        transform: FrameTransform::Raw,
    }
}

fn open(mode: &str) -> MameSession {
    MameSession::launch(&launch(mode), None).unwrap()
}

fn pad(port: u32, buttons: u16) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    }
}

#[derive(Default)]
struct Audio(Vec<(u64, Vec<[i16; 2]>)>);

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate.numerator, 48000);
        assert_eq!(batch.rate.denominator.get(), 1);
        self.0.push((batch.first, batch.frames.to_vec()));
    }
}

#[derive(Default)]
struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {
        panic!("unexpected effect");
    }
}

#[derive(Default)]
struct Capture {
    pictures: Vec<Vec<u8>>,
    audio: Audio,
    effects: Effects,
}

impl SeatSink for Capture {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.audio,
            effects: &mut self.effects,
        }
    }

    fn video(&mut self, picture: VideoOut<'_>) {
        let VideoOut::Software(frame) = picture else {
            panic!("missing raster")
        };
        assert_eq!((frame.width, frame.height, frame.pitch), (2, 1, 8));
        assert_eq!(frame.format, PixelFormat::Xrgb8888);
        self.pictures.push(frame.pixels.to_vec());
    }

    fn mark(&mut self) {
        panic!("unlinked seat");
    }

    fn take_back(&mut self) {
        panic!("unlinked seat");
    }
}

impl Capture {
    fn run(&mut self, session: &mut dyn CoreSession, ctl: RunControl) -> RunOutcome {
        let mut output = FrameOutputs {
            video: VideoOut::Duplicate,
            audio: &mut self.audio,
            effects: &mut self.effects,
        };
        let outcome = session.run_frame(ctl, &mut output);
        if ctl.video && outcome == RunOutcome::FrameDone {
            let picture = output.video;
            self.video(picture);
        } else {
            assert_eq!(output.video, VideoOut::None);
        }
        outcome
    }
}

#[test]
fn contract_reports_only_the_negotiated_surface_and_refuses_every_claim() {
    let mut session = open("fast");
    assert_eq!(session.info().build_id, "synthetic");
    assert_eq!(session.info().version, "0.289");
    assert_eq!(session.screen(), ":screen");
    assert_eq!(session.identity().system, "mame:fast");
    assert_eq!(session.identity().media, [1; 32]);
    assert_eq!(session.av_info().fps.numerator, 100);
    assert_eq!(session.av_info().fps.denominator.get(), 1);
    assert_eq!(*session.caps(), SessionCaps::default());
    assert!(session.options().schema().is_empty());
    assert!(session.options().categories().is_empty());
    assert!(session.options().value("unknown").is_none());
    assert_eq!(session.ports().device(0), Some(1));
    assert_eq!(session.ports().devices(1).len(), 1);
    assert!(session.ports().devices(2).is_empty());
    assert_eq!(session.ports().set_device(0, 1), Ok(()));
    assert_eq!(
        session.ports().set_device(0, 2),
        Err(ControlError::Unsupported)
    );
    assert!(session.media().is_none());
    assert!(session.memory().descriptors().is_empty());
    assert!(session.memory().view(0).is_none());
    assert!(session.levels().is_none());
    assert!(session.probe().is_none());
    assert!(session.layers().is_none());
    assert!(session.aux().is_none());
    assert!(session.take_guest_diagnostics().is_empty());
    assert!(session.execution().is_none());
    assert!(session.lighter_execution().is_none());
    assert_eq!(
        session.switch_proved(ExecutionProfile::Exact),
        Err(EventError::Unsupported)
    );

    let report = session.integrity();
    let entries = entry_list(session.options().schema(), &report);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(
            refused_class(claim, &entries),
            Some(EnhancementClass::MachineAltering)
        );
        assert_eq!(session.claim(claim), Err(Fault::ClaimRefused));
        let mut config = launch("fast");
        config.executable.clear();
        assert!(matches!(
            MameSession::launch(&config, Some(claim)),
            Err(Fault::ClaimRefused)
        ));
    }
}

#[test]
fn pads_are_atomic_and_retained_fields_deliver_the_actual_hook_blocks() {
    let mut session = open("fast");
    let mut out = Capture::default();
    session.push_event(pad(0, 4)).unwrap();
    session.push_event(pad(1, 256)).unwrap();
    assert_eq!(
        session.admit(&[pad(0, 0), pad(2, 0)]),
        Err(EventError::Unsupported)
    );
    assert_eq!(session.push_event(pad(0, 1)), Err(EventError::Unsupported));
    let timed = HostEvent {
        at: Some(Time::default()),
        ..pad(0, 0)
    };
    assert_eq!(session.push_event(timed), Err(EventError::Unsupported));
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
        assert!(matches!(
            out.run(&mut session, RunControl { phase, ..RUN }),
            RunOutcome::Stopped(_)
        ));
    }
    assert_eq!(session.stamp(), session.origin());
    assert_eq!(session.cut().edge, 0);
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[0], [4, 0, 0, 0, 0, 1, 1, 0]);
    assert!(out.audio.0.is_empty());
    assert_eq!(session.stamp().time.seconds, 62);
    assert_eq!(session.stamp().time.attoseconds, 0);
    session.release_port(0).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.reset(ResetKind::Soft), Err(EventError::Full));
    assert_eq!(
        session.reset(ResetKind::PowerOn),
        Err(EventError::Unsupported)
    );
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[1], [0, 0, 1, 0, 0, 1, 2, 0]);
    assert_eq!(out.audio.0[0], (0, vec![[8192, -16384]; 2]));
    assert_eq!(out.audio.0[1], (2, vec![[32767, -32768]; 958]));
    assert_eq!(
        session.speaker_blocks()[1].samples[0][0].to_bits(),
        2.0_f32.to_bits()
    );
    let muted = RunControl {
        audio: false,
        video: false,
        audio_never_needed: true,
        ..RUN
    };
    for _ in 0..2 {
        assert_eq!(out.run(&mut session, muted), RunOutcome::FrameDone);
    }
    assert_eq!(session.speaker_blocks()[0].first, 960);
    assert_eq!(out.pictures.len(), 2);
    for _ in 0..2 {
        assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    }
    assert_eq!(session.speaker_blocks()[0].first, 1920);
    assert_eq!(out.audio.0[2].0, 960);
    assert_eq!(session.cut().edge, 6);
}

#[derive(Default)]
struct Image(Vec<u8>);

impl StateSink for Image {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend(bytes);
        Ok(())
    }
}

#[test]
fn inspection_and_same_instance_buffers_preserve_the_cut_and_staged_input() {
    let mut session = open("slow");
    let mut out = Capture::default();
    let mut image = Image::default();
    assert_eq!(session.register(":cpu", "PC"), Ok(0x1234));
    assert_eq!(session.register(":cpu", "XX"), Err(Fault::Unavailable));
    assert_eq!(session.ram(":cpu", "program", 100, 3), Ok(vec![0, 255, 1]));
    assert_eq!(session.ram(":cpu", "io", 0, 4), Err(Fault::Unavailable));
    assert_eq!(
        session.ram(":cpu", "program", u32::MAX, 2),
        Err(Fault::Configuration)
    );
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    session.push_event(pad(0, 4)).unwrap();
    let saved = session.stamp();
    let token = session.save_state(SAME, &mut image).unwrap();
    assert_eq!(token, StateToken::Unmanaged);
    assert_eq!(session.stamp(), saved);
    session.release_state(token);
    let src = StateSource::Bytes(&image.0);
    session.push_event(pad(0, 0)).unwrap();
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[1][0], 0);
    for ctx in [
        StateContext::File,
        StateContext::Netplay,
        StateContext::SameBinary,
        StateContext::SameInstanceManaged,
    ] {
        assert_eq!(
            session.save_state(ctx, &mut Image::default()),
            Err(StateError::Unsupported)
        );
        assert_eq!(session.load_state(ctx, src), Err(StateError::Unsupported));
    }
    assert_eq!(
        session.load_state(SAME, StateSource::Managed([0; 16])),
        Err(StateError::Unsupported)
    );
    assert_eq!(
        session.load_state(SAME, StateSource::Bytes(&[])),
        Err(StateError::Invalid)
    );
    let mut corrupt = image.0.clone();
    corrupt[21] ^= 1;
    assert_eq!(
        session.load_state(SAME, StateSource::Bytes(&corrupt)),
        Err(StateError::Incompatible)
    );
    assert_eq!(session.cut().edge, 2);
    session.load_state(SAME, src).unwrap();
    assert_eq!(session.stamp(), saved);
    assert_eq!(session.cut().edge, 1);
    assert!(session.speaker_blocks().is_empty());
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[2], [4, 0, 0, 0, 0, 0, 2, 0]);
    assert_eq!(out.audio.0[4].0, 1920);
    assert_eq!(session.speaker_blocks()[0].first, 960);
    let mut fresh = session.hard_reset().unwrap();
    assert_eq!(fresh.cut().edge, 0);
    assert_eq!(fresh.load_state(SAME, src), Err(StateError::Incompatible));
    assert_eq!(out.run(&mut fresh, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[3], out.pictures[0]);
}

#[test]
fn unsupported_save_is_recoverable_but_an_uncertain_restore_retires_the_peer() {
    let mut session = open("nosave");
    let mut image = Image::default();
    assert_eq!(
        session.save_state(SAME, &mut image),
        Err(StateError::Unsupported)
    );
    assert_eq!(session.fault(), None);
    assert!(image.0.is_empty());
    assert_eq!(session.register(":cpu", "PC"), Ok(0x1234));
    let mut session = open("badload");
    session.save_state(SAME, &mut image).unwrap();
    assert_eq!(
        session.load_state(SAME, StateSource::Bytes(&image.0)),
        Err(StateError::Invalid)
    );
    assert_eq!(session.fault(), Some(Fault::BadCut));
    assert_eq!(session.push_event(pad(0, 0)), Err(EventError::Refused));
}

#[test]
fn malformed_restored_grid_retires_the_peer_without_moving_the_cut() {
    let mut session = open("badloadgrid");
    let mut image = Image::default();
    session.save_state(SAME, &mut image).unwrap();
    let mut out = Capture::default();
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    let last = session.stamp();
    assert_eq!(
        session.load_state(SAME, StateSource::Bytes(&image.0)),
        Err(StateError::Invalid)
    );
    assert_eq!(session.fault(), Some(Fault::Protocol));
    assert_eq!(session.stamp(), last);
    assert_eq!(session.cut().edge, 1);
}

#[test]
fn wrong_build_and_invalid_mapping_are_refused_before_any_credit() {
    let mut relative = launch("fast");
    relative.speakers[1].tag = "mono".into();
    assert!(matches!(
        MameSession::launch(&relative, None),
        Err(Fault::Configuration)
    ));
    assert!(matches!(
        MameSession::launch(&launch(&"x".repeat(256)), None),
        Err(Fault::Configuration)
    ));
    assert!(matches!(
        MameSession::launch(&launch("old"), None),
        Err(Fault::Configuration)
    ));
    let mut config = launch("fast");
    config.bindings[1] = config.bindings[0].clone();
    assert!(matches!(
        MameSession::launch(&config, None),
        Err(Fault::Configuration)
    ));
    assert!(matches!(
        MameSession::launch(&launch("-console"), None),
        Err(Fault::Configuration)
    ));
}

#[test]
fn stale_malformed_and_dead_peers_never_publish_or_retry_a_field() {
    for mode in [
        "crash", "partial", "stale", "sequence", "oversize", "jump", "drift", "nan", "gap",
        "trailing", "refusal",
    ] {
        let mut session = open(mode);
        let mut out = Capture::default();
        for _ in 0..2 {
            let RunOutcome::Stopped(reason) = out.run(&mut session, RUN) else {
                panic!("{mode}")
            };
            assert_eq!(reason.cut.edge, 0);
            assert!(!reason.field_finalized);
            assert!(!reason.device_errors.is_empty());
        }
        assert!(out.pictures.is_empty() && out.audio.0.is_empty());
        let fault = match mode {
            "crash" | "partial" => Fault::Disconnected,
            "jump" | "drift" => Fault::BadCut,
            _ => Fault::Protocol,
        };
        assert_eq!(session.fault(), Some(fault), "{mode}");
        assert_eq!(
            session.save_state(SAME, &mut Image::default()),
            Err(StateError::Invalid)
        );
    }
}

#[test]
fn a_missing_sound_tap_cannot_silently_run_forever() {
    let mut session = open("silent");
    let mut out = Capture::default();
    for _ in 0..2 {
        assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    }
    assert!(matches!(out.run(&mut session, RUN), RunOutcome::Stopped(_)));
    assert_eq!(session.fault(), Some(Fault::BadCut));
    assert_eq!(session.cut().edge, 2);
    assert!(out.audio.0.is_empty());
}

#[test]
fn deadline_covers_startup_a_stalled_reply_and_a_blocked_write() {
    let timed = |mode| {
        let mut config = launch(mode);
        config.timeout = Duration::from_secs(2);
        MameSession::launch(&config, None)
    };
    assert!(matches!(timed("hangopen"), Err(Fault::Timeout)));
    let mut session = timed("hang").unwrap();
    assert!(matches!(
        Capture::default().run(&mut session, RUN),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(session.fault(), Some(Fault::Timeout));
    let mut session = timed("hangload").unwrap();
    let mut image = Image::default();
    session.save_state(SAME, &mut image).unwrap();
    assert_eq!(
        session.load_state(SAME, StateSource::Bytes(&image.0)),
        Err(StateError::Invalid)
    );
    assert_eq!(session.fault(), Some(Fault::Timeout));
}

#[derive(Default)]
struct Host {
    captures: [Capture; 2],
    polls: usize,
}

impl BenchHost for Host {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        self.polls += 1;
        HostSample {
            pads: vec![4],
            direct: vec![],
        }
    }

    fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
        &mut self.captures[usize::from(seat.0)]
    }
}

#[test]
fn workbench_orders_unequal_grids_and_releases_a_disconnected_pad() {
    let mut fast = open("fast");
    assert!(fast.manifest().is_none());
    assert_eq!(fast.digest(), Err(StateError::Unsupported));
    assert_eq!(fast.checkpoint(), Err(StateError::Unsupported));
    assert_eq!(
        fast.restore(&SeatImage(vec![])),
        Err(StateError::Unsupported)
    );
    let mut host = Host::default();
    assert_eq!(
        fast.turn(TurnBound::Until(Time::default()), &mut host.captures[0]),
        TurnOutcome::Failed(SeatFault::Contract)
    );
    let router = InputRouter::new(vec![Route::Mirror {
        seats: vec![(SeatIndex(0), 0), (SeatIndex(1), 0)],
    }]);
    let mut bench = Bench::power_on(vec![(fast, 0), (open("slow"), 0)], router).unwrap();
    for index in [0, 1] {
        let report = bench.step(&mut host).unwrap();
        assert_eq!(report.seat, SeatIndex(index));
        assert_eq!(report.end, TurnEnd::Complete);
        assert!(report.refused.is_empty());
        assert_eq!(host.captures[usize::from(index)].pictures[0][0], 4);
    }
    assert_eq!(host.polls, 1);
    assert!(
        bench
            .apply(BenchEvent::Route {
                player: 0,
                route: Route::DISCONNECTED
            })
            .unwrap()
            .is_empty()
    );
    for index in [0, 0, 1] {
        let report = bench.step(&mut host).unwrap();
        assert_eq!(report.seat, SeatIndex(index));
        assert_eq!(report.end, TurnEnd::Complete);
        assert_eq!(
            host.captures[usize::from(index)].pictures.last().unwrap()[0],
            0
        );
    }
    assert_eq!(bench.turns(), 5);
}

#[test]
fn a_reference_fault_stops_the_bench_without_a_fictitious_completion() {
    let mut bench = Bench::power_on(vec![(open("crash"), 0)], InputRouter::default()).unwrap();
    let report = bench.step(&mut Host::default()).unwrap();
    assert!(matches!(
        report.end,
        TurnEnd::Failed(SeatFault::Reported(_))
    ));
    assert_eq!(bench.status(), BenchStatus::Faulted(SeatIndex(0)));
    assert_eq!(bench.seat(SeatIndex(0)).unwrap().cut().edge, 0);
}

#[cfg(target_os = "linux")]
fn lua_machine(mode: &str) -> MameSession {
    let mut config = launch(mode);
    config.executable = config.rom_path.join("tests/machine.lua");
    MameSession::launch(&config, None).unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn lua_post_counts_credits_through_crtc_and_snapshot_changes() {
    let mut config = launch("post");
    config.executable = config.rom_path.join("tests/machine.lua");
    config.transform = FrameTransform::Rotate(Rotation::Deg90);
    let mut session = MameSession::launch(&config, None).unwrap();
    let opening = session.av_info();
    let mut audio = Audio::default();
    let mut saved = Image::default();
    for edge in 1..=204 {
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut Effects,
        };
        assert_eq!(session.run_frame(RUN, &mut output), RunOutcome::FrameDone);
        let VideoOut::Software(frame) = output.video else {
            panic!("missing raster at {edge}");
        };
        let dims = match edge {
            202 => (200, 320),
            203 => (2, 3),
            _ => (1, 2),
        };
        assert_eq!((frame.width, frame.height), dims);
        assert_eq!(frame.pitch, frame.width * 4);
        assert_eq!(frame.pixels.len(), (frame.pitch * frame.height) as usize);
        if edge == 202 {
            assert!(frame.pixels.iter().all(|&b| b == 0));
        } else if edge == 203 {
            let rotated: Vec<_> = frame.pixels.chunks_exact(4).map(|p| p[0]).collect();
            assert_eq!(rotated, [4, 1, 5, 2, 6, 3]);
        }
        let av = session.av_info();
        assert_eq!((av.width, av.height), dims);
        let hz = if (201..=203).contains(&edge) { 100 } else { 50 };
        assert_eq!((av.fps.numerator, av.fps.denominator.get()), (hz, 1));
        assert_eq!(session.rate(), opening.fps);
        assert_eq!(session.cut().edge, edge);
        let blocks = session.speaker_blocks();
        match edge {
            199 => {
                assert_eq!(session.stamp().frame, 240);
                assert!(blocks.is_empty());
            }
            200 => {
                assert_eq!(session.stamp().frame, 243);
                assert_eq!(blocks.len(), 2);
            }
            201 => {
                assert_eq!(session.stamp().frame, 0);
                assert_eq!(blocks.len(), 2);
                assert_eq!(blocks[0].first, 200 * 960);
                assert_eq!(blocks[1].first, 201 * 960);
                assert!(blocks[0].at < blocks[1].at);
            }
            202 => {
                for _ in 0..3 {
                    assert_eq!(
                        session.save_state(SAME, &mut saved),
                        Err(StateError::Unsupported)
                    );
                }
                session.save_state(SAME, &mut saved).unwrap();
            }
            _ => {}
        }
    }
    assert_eq!(session.av_info(), opening);
    assert_eq!(audio.0.len(), 204);
    session
        .load_state(SAME, StateSource::Bytes(&saved.0))
        .unwrap();
    assert_eq!(session.cut().edge, 202);
    let restored = session.av_info();
    assert_eq!((restored.width, restored.height), (200, 320));
    assert_eq!(restored.fps.numerator, 100);
    let fresh = session.hard_reset().unwrap();
    assert_eq!(fresh.av_info(), opening);
    assert_eq!(fresh.cut().edge, 0);
}

#[cfg(target_os = "linux")]
#[test]
fn lua_invalid_clocks_retire_at_the_last_good_field() {
    for (mode, fault) in [
        ("backwards", Fault::BadCut),
        ("stalled", Fault::BadCut),
        ("badclock", Fault::Protocol),
        ("badrate", Fault::Protocol),
    ] {
        let mut session = lua_machine(mode);
        let mut out = Capture::default();
        assert_eq!(
            session.turn(TurnBound::Field, &mut out),
            TurnOutcome::Reached
        );
        let last = session.stamp();
        for _ in 0..2 {
            assert!(matches!(out.run(&mut session, RUN), RunOutcome::Stopped(_)));
            assert_eq!(session.fault(), Some(fault), "{mode}");
            assert_eq!(session.stamp(), last);
            assert_eq!(session.cut().edge, 1);
            assert_eq!((out.pictures.len(), out.audio.0.len()), (1, 1));
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn lua_captures_the_published_static_menu_and_each_cursor_transition() {
    let mut session = lua_machine("static");
    let mut out = Capture::default();
    for frame in 1..=280 {
        assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
        assert_eq!(session.stamp().frame, frame);
        let menu = u8::from(frame >= 2);
        assert_eq!(out.pictures.last().unwrap(), &[menu, 0, 0, 0, 0, 0, 0, 0]);
    }
    for cursor in [1_u8, 1, 0, 1, 0, 0] {
        session.push_event(pad(0, u16::from(cursor) << 2)).unwrap();
        assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
        assert_eq!(out.pictures.last().unwrap(), &[1, 0, 0, 0, cursor, 0, 0, 0]);
    }
    assert_eq!(session.cut().edge, 286);
    assert_eq!(session.stamp().frame, 286);
    assert_eq!(session.speaker_blocks()[0].first, 285 * 960);
}

#[cfg(target_os = "linux")]
#[test]
fn lua_keeps_rotated_and_flipped_snapshots_in_raw_order() {
    for mode in ["rot270", "flip"] {
        let mut session = lua_machine(mode);
        let mut out = Capture::default();
        session.push_event(pad(1, 256)).unwrap();
        assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
        assert_eq!(out.pictures[0], [0, 1, 0, 0, 1, 0, 0, 0]);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn lua_rejects_a_truncated_snapshot_without_publishing_a_field() {
    let mut session = lua_machine("short");
    let mut out = Capture::default();
    assert!(matches!(out.run(&mut session, RUN), RunOutcome::Stopped(_)));
    assert_eq!(session.stamp(), session.origin());
    assert!(out.pictures.is_empty() && out.audio.0.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn lua_resolves_owner_and_cpu_ram_without_reading_the_bus() {
    let mut session = lua_machine("synthetic");
    let cpu = ":maincpu";
    let expected: Vec<_> = (0_u8..190)
        .map(|i| i.wrapping_mul(3).wrapping_add(7))
        .collect();
    assert_eq!(session.ram(cpu, "program", 0x1000, 190), Ok(expected));
    assert_eq!(session.ram(cpu, "program", 0x17fe, 2), Ok(vec![1, 4]));
    // Absolute and parent-relative paths can resolve to the same full tag
    // from several devices without making the backing ambiguous.
    assert_eq!(session.ram(cpu, "program", 0xa001, 2), Ok(vec![10, 13]));
    assert_eq!(session.ram(cpu, "program", 0xb002, 2), Ok(vec![13, 16]));
    for (addr, len) in [
        (0x0fff, 2), // straddles the start
        (0x17ff, 2), // straddles the end
        (0x2000, 1), // delegate with a valid share tag
        (0x3000, 1), // port with a valid share tag
        (0x4000, 3), // overlapping device handler
        (0x5000, 1), // same name on both devices
        (0x6000, 1), // wide backing
        (0x7000, 1), // undersized backing
        (0x8000, 1), // missing backing
        (0x9000, 1), // owner and imported subdevice both have a 2 KiB buffer
        (0xc000, 1), // empty share tag
    ] {
        assert_eq!(
            session.ram(cpu, "program", addr, len),
            Err(Fault::Unavailable),
            "addr=0x{addr:x}"
        );
    }
    assert_eq!(session.ram(cpu, "program", 0x40, 2), Ok(vec![7, 10]));
    assert_eq!(session.register(cpu, "BUS_READS"), Ok(0));
    assert_eq!(session.stamp(), session.origin());
}

#[cfg(target_os = "linux")]
#[test]
fn packaged_bootstrap_drives_a_synthetic_lua_machine() {
    let mut session = lua_machine("synthetic");
    assert_eq!(session.register(":cpu", "WIDE"), Ok(u64::MAX));
    assert_eq!(session.register(":cpu", "FLOAT"), Err(Fault::Unavailable));
    assert_eq!(session.ram(":cpu", "program", 101, 2), Ok(vec![241, 242]));
    assert_eq!(
        session.ram(":cpu", "ambiguous", 100, 2),
        Err(Fault::Unavailable)
    );
    let mut out = Capture::default();
    let mut image = Image::default();
    for _ in 0..3 {
        assert_eq!(
            session.save_state(SAME, &mut image),
            Err(StateError::Unsupported)
        );
    }
    session.push_event(pad(0, 4)).unwrap();
    session.save_state(SAME, &mut image).unwrap();
    session.push_event(pad(1, 256)).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[0], [1, 1, 1, 0, 1, 0, 0, 0]);
    assert_eq!(out.audio.0[0].1[0], [-16384, -16384]);
    session
        .load_state(SAME, StateSource::Bytes(&image.0))
        .unwrap();
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[1], [1, 0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(session.speaker_blocks()[0].first, 0);
    // Save at frame 1, advance 5 frames to frame 6, load back to frame 1,
    // immediately save & load again while paused, then advance cleanly to frame 2.
    let mut later = Image::default();
    let saved_stamp = session.stamp();
    session.save_state(SAME, &mut later).unwrap();
    for _ in 0..5 {
        assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    }
    assert_eq!(session.cut().edge, 6);
    session
        .load_state(SAME, StateSource::Bytes(&later.0))
        .unwrap();
    assert_eq!(session.cut().edge, 1);
    assert_eq!(session.stamp(), saved_stamp);
    let mut nested = Image::default();
    session.save_state(SAME, &mut nested).unwrap();
    session
        .load_state(SAME, StateSource::Bytes(&nested.0))
        .unwrap();
    assert_eq!(session.stamp(), saved_stamp);
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(session.cut().edge, 2);
    let mut fresh = session.hard_reset().unwrap();
    assert_eq!(out.run(&mut fresh, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures.last().unwrap(), &[0, 0, 0, 0, 1, 0, 0, 0]);
}

#[test]
fn media_slots_are_validated_and_passed_to_child_argv() {
    let mut config = launch("media");
    config.media.insert("cart".into(), "frogger".into());
    config
        .media
        .insert("flop1".into(), "/roms/frogger.d64".into());
    let session = MameSession::launch(&config, None).unwrap();
    assert_eq!(session.screen(), ":screen");

    let mut bad_slot = launch("fast");
    bad_slot.media.insert("video".into(), "opengl".into());
    assert!(matches!(
        MameSession::launch(&bad_slot, None),
        Err(Fault::Configuration)
    ));

    let mut bad_value = launch("fast");
    bad_value.media.insert("cart".into(), "-console".into());
    assert!(matches!(
        MameSession::launch(&bad_value, None),
        Err(Fault::Configuration)
    ));
}

#[test]
fn upright_and_explicit_rotation_transform_xrgb8888_frames() {
    let capture = |transform: FrameTransform| -> (u32, u32, Rotation, Rotation, Vec<u8>) {
        let mut config = launch("rot90");
        config.transform = transform;
        let mut session = MameSession::launch(&config, None).unwrap();
        let mut audio = Audio::default();
        let mut effects = Effects;
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        assert_eq!(session.run_frame(RUN, &mut output), RunOutcome::FrameDone);
        let VideoOut::Software(frame) = output.video else {
            panic!("missing raster");
        };
        assert_eq!(frame.pitch, frame.width * 4);
        assert_eq!(frame.format, PixelFormat::Xrgb8888);
        let pixels = frame.pixels.to_vec();
        let dims = (frame.width, frame.height);
        (
            dims.0,
            dims.1,
            session.orientation().rotation,
            session.applied_orientation().rotation,
            pixels,
        )
    };
    let px = |id: u8| [id, id + 10, id + 20, 0];

    let (w, h, raw_rot, applied, pixels) = capture(FrameTransform::Raw);
    assert_eq!(
        (w, h, raw_rot, applied),
        (3, 2, Rotation::Deg90, Rotation::Deg0)
    );
    assert_eq!(
        pixels,
        [1, 2, 3, 4, 5, 6]
            .into_iter()
            .flat_map(px)
            .collect::<Vec<_>>()
    );

    let (w, h, raw_rot, applied, pixels) = capture(FrameTransform::Upright);
    assert_eq!(
        (w, h, raw_rot, applied),
        (2, 3, Rotation::Deg90, Rotation::Deg90)
    );
    assert_eq!(
        pixels,
        [4, 1, 5, 2, 6, 3]
            .into_iter()
            .flat_map(px)
            .collect::<Vec<_>>()
    );

    let (w, h, _, applied, pixels) = capture(FrameTransform::Rotate(Rotation::Deg180));
    assert_eq!((w, h, applied), (3, 2, Rotation::Deg180));
    assert_eq!(
        pixels,
        [6, 5, 4, 3, 2, 1]
            .into_iter()
            .flat_map(px)
            .collect::<Vec<_>>()
    );

    let (w, h, _, applied, pixels) = capture(FrameTransform::Rotate(Rotation::Deg270));
    assert_eq!((w, h, applied), (2, 3, Rotation::Deg270));
    assert_eq!(
        pixels,
        [3, 6, 2, 5, 1, 4]
            .into_iter()
            .flat_map(px)
            .collect::<Vec<_>>()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn lua_bootstrap_supports_keyboard_and_mirrored_ram() {
    let mut config = launch("synthetic");
    config.executable = config.rom_path.join("tests/machine.lua");
    config.bindings.push(Binding {
        port: 0,
        button: 0,
        tag: ":KBD1".into(),
        mask: 4,
        token: "KEYBOARD".into(),
    });
    config.bindings.push(Binding {
        port: 1,
        button: 1,
        tag: ":KBD2".into(),
        mask: 8,
        token: "KEYBOARD".into(),
    });
    let mut session = MameSession::launch(&config, None).unwrap();
    // Primary and mirrored windows of pure RAM share succeed even with unrelated mirrored MMIO.
    assert_eq!(
        session.ram(":cpu", "mirrored", 0x8000, 4),
        Ok(vec![240, 241, 242, 243])
    );
    assert_eq!(
        session.ram(":cpu", "mirrored", 0x8008, 4),
        Ok(vec![240, 241, 242, 243])
    );
    assert_eq!(
        session.ram(":cpu", "mirrored", 0x8009, 2),
        Ok(vec![241, 242])
    );
    // Straddling a contiguous mirror boundary wraps cleanly into the backing share.
    assert_eq!(
        session.ram(":cpu", "mirrored", 0x4002, 4),
        Ok(vec![30, 40, 10, 20])
    );
    // Gaps, mirrored MMIO, degenerate mirrors, and masked entries remain strictly refused.
    for (addr, len) in [
        (0x8003, 2),
        (0xd000, 2),
        (0xd100, 2),
        (0x2000, 2),
        (0x3000, 2),
    ] {
        assert_eq!(
            session.ram(":cpu", "mirrored", addr, len),
            Err(Fault::Unavailable),
            "addr=0x{addr:x}"
        );
    }
    // Press both keyboard bits and verify boot.lua drives field.type_class == "keyboard".
    session.push_event(pad(0, 1)).unwrap();
    session.push_event(pad(1, 2)).unwrap();
    let mut out = Capture::default();
    assert_eq!(out.run(&mut session, RUN), RunOutcome::FrameDone);
    assert_eq!(out.pictures[0][3], 3);
}

#[cfg(target_os = "linux")]
#[test]
fn lua_bootstrap_supports_svg_and_upright_orientation() {
    // 1. SVG screen capture (e.g. Coleco Mini-Arcade VFD cfrogger).
    let mut svg = launch("svg");
    svg.executable = svg.rom_path.join("tests/machine.lua");
    let mut svg_session = MameSession::launch(&svg, None).unwrap();
    let av = svg_session.av_info();
    assert_eq!((av.width, av.height), (4, 2));
    let mut audio = Audio::default();
    let mut effects = Effects;
    let mut frame_out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    assert_eq!(
        svg_session.run_frame(RUN, &mut frame_out),
        RunOutcome::FrameDone
    );
    let VideoOut::Software(frame) = frame_out.video else {
        panic!("missing svg raster");
    };
    assert_eq!((frame.width, frame.height, frame.pitch), (4, 2, 16));
    assert_eq!(frame.pixels.len(), 32);
    assert_eq!(&frame.pixels[..4], &[1, 31, 61, 0]);
    assert_eq!(&frame.pixels[28..32], &[8, 38, 68, 0]);

    // 2. Vector screens remain refused.
    let mut vec_cfg = launch("vector");
    vec_cfg.executable = vec_cfg.rom_path.join("tests/machine.lua");
    assert!(MameSession::launch(&vec_cfg, None).is_err());

    // 3. Real boot.lua screen:orientation() drives upright rotation.
    let mut rot = launch("rot90");
    rot.executable = rot.rom_path.join("tests/machine.lua");
    rot.transform = FrameTransform::Upright;
    let mut rot_session = MameSession::launch(&rot, None).unwrap();
    assert_eq!(rot_session.orientation().rotation, Rotation::Deg90);
    assert_eq!(rot_session.applied_orientation().rotation, Rotation::Deg90);
    let rot_av = rot_session.av_info();
    assert_eq!((rot_av.width, rot_av.height), (2, 3));
    let mut rot_out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    assert_eq!(
        rot_session.run_frame(RUN, &mut rot_out),
        RunOutcome::FrameDone
    );
    let VideoOut::Software(rot_frame) = rot_out.video else {
        panic!("missing rotated raster");
    };
    assert_eq!(&rot_frame.pixels[..4], &[4, 14, 24, 0]);
    assert_eq!(&rot_frame.pixels[4..8], &[1, 11, 21, 0]);
}

#[cfg(target_os = "linux")]
#[test]
fn zx81_uses_cpu_backing_only_within_installed_ram() {
    let mut seat = lua_machine("zx81");
    let read =
        |seat: &mut MameSession, address, length| seat.ram(":maincpu", "program", address, length);
    assert_eq!(read(&mut seat, 0x4000, 10), Ok((0..10).collect()));
    let expected = (0_u8..=255).cycle().skip(0x7d).take(793).collect();
    assert_eq!(read(&mut seat, 0x667d, 793), Ok(expected));
    assert_eq!(read(&mut seat, 0x7fff, 1), Ok(vec![255]));
    for (base, len) in [
        (0x3fff, 2),
        (0x7fff, 2),
        (0x8000, 1),
        (0x4064, 1),
        (0x4065, 1),
    ] {
        assert_eq!(read(&mut seat, base, len), Err(Fault::Unavailable));
    }
    assert_eq!(seat.register(":maincpu", "BUS_READS"), Ok(0));
    assert_eq!(
        seat.save_state(SAME, &mut Image::default()),
        Err(StateError::Unsupported)
    );
    assert_eq!(seat.stamp(), seat.origin());
    assert_eq!(seat.fault(), None);
}

#[test]
fn inconsistent_cassette_acknowledgement_retires_the_peer() {
    let mut seat = open("badtape");
    assert_eq!(
        seat.tape(top_mame_seat::TapeAction::Play, Some(":cassette")),
        Err(Fault::Protocol)
    );
    assert_eq!(seat.fault(), Some(Fault::Protocol));
}

#[cfg(target_os = "linux")]
#[test]
fn cassette_controls_stay_parked_and_refusals_are_recoverable() {
    use top_mame_seat::TapeAction::{Play, Rewind, Status, Stop};
    assert_eq!(
        lua_machine("synthetic").tape(Status, None),
        Err(Fault::NoCassette)
    );
    let mut decks = lua_machine("decks");
    assert_eq!(decks.tape(Play, None), Err(Fault::AmbiguousCassette));
    assert_eq!(decks.tape(Play, Some(":empty")), Err(Fault::EmptyCassette));
    let tag = Some(":cassette");
    assert_eq!(decks.tape(Rewind, tag), Err(Fault::Unavailable));
    assert!(decks.tape(Status, tag).unwrap().stopped);

    let mut seat = lua_machine("zx81");
    assert!(seat.tape(Status, None).unwrap().stopped);
    assert!(seat.tape(Play, tag).unwrap().playing);
    assert_eq!(seat.tape(Status, None).unwrap().position.to_bits(), 0);
    assert_eq!(seat.stamp(), seat.origin());
    Capture::default().run(&mut seat, RUN);
    let stamp = seat.stamp();
    assert_ne!(stamp, seat.origin());
    assert!(seat.tape(Stop, None).unwrap().position > 0.0);
    let deck = seat.tape(Rewind, None).unwrap();
    assert!(deck.stopped && !deck.playing && deck.motor_state);
    assert_eq!(deck.position.to_bits(), 0);
    assert_eq!(seat.stamp(), stamp);
}
