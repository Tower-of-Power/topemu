// SPDX-License-Identifier: MPL-2.0
//! Run a synthetic TPB1 executable on real pipes. No media or native core.
#![cfg(unix)]

use std::{num::NonZeroU64, path::Path, time::Duration};

use serde_json::{Value, json};
use top_host_api::{
    AudioSink, ControlError, CoreSession, Effect, EffectSink, EnhancementClass, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityClaim, IntegrityReport,
    PcmBatch, PixelFormat, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext,
    StateError, StateSink, StateSource, StateToken, Time, VideoOut, entry_list, refused_class,
};
use top_tpb_seat::{Binding, Fault, Launch, RunGuard, TpbSession};
use top_workbench::{
    Bench, BenchEvent, BenchHost, BenchStatus, ConnectorName, HostSample, InputRouter, Instant,
    Route, SaveError, Seat, SeatFault, SeatIdentity, SeatImage, SeatIndex, SeatOutputs, SeatSink,
    TurnBound, TurnEnd, TurnOutcome,
};

const RUN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const SAME: StateContext = StateContext::SameInstance;
const RIGHT: u16 = 1 << 7;
const A: u16 = 1 << 8;

fn launch(mode: &str) -> Launch {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    Launch {
        executable: root.join("tests/peer.py"),
        args: (mode == "noargs").then(Vec::new),
        cwd: Some(root.join("tests")),
        env: vec![("TPB_TEST_MODE".into(), mode.into())],
        bindings: vec![
            Binding {
                port: 0,
                bit: 7,
                name: "RIGHT".into(),
            },
            Binding {
                port: 0,
                bit: 8,
                name: "a".into(),
            },
            Binding {
                port: 1,
                bit: 8,
                name: "A".into(),
            },
        ],
        media_digest: [1; 32],
        options_digest: [2; 32],
        law_digest: [3; 16],
        timeout: Duration::from_secs(5),
    }
}

fn open(mode: &str) -> TpbSession {
    TpbSession::launch(&launch(mode), None, &mut RunGuard::default()).unwrap()
}

fn pad(port: u32, buttons: u16) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    }
}

fn reset() -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Reset(ResetKind::PowerOn),
    }
}

#[derive(Default)]
struct Image(Vec<u8>);

impl StateSink for Image {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[derive(Default)]
struct Audio(Vec<(u64, Vec<[i16; 2]>)>);

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate.numerator, 44100);
        assert_eq!(batch.rate.denominator.get(), 1);
        assert!(!batch.frames.is_empty());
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
        assert_eq!(frame.pitch, frame.width * 4);
        assert_eq!(frame.height, 1);
        assert_eq!(frame.pixels.len(), frame.pitch as usize);
        assert_eq!(frame.format, PixelFormat::Xrgb8888);
        self.pictures.push(frame.pixels.to_vec());
    }

    fn mark(&mut self) {
        panic!("speculation");
    }

    fn take_back(&mut self) {
        panic!("rollback");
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
fn no_claim_before_spawn_at_dispatch_or_after_removal() {
    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];
    let mut guard = RunGuard::default();
    let mut invalid = launch("normal");
    invalid.executable.clear();
    for claim in claims {
        assert!(matches!(
            TpbSession::launch(&invalid, Some(claim), &mut guard),
            Err(Fault::ClaimRefused)
        ));
    }
    assert!(!guard.has_reference_history());
    let mut port = TpbSession::launch(&launch("normal"), None, &mut guard).unwrap();
    let report = port.integrity();
    let entries = entry_list(port.options().schema(), &report);
    for claim in claims {
        assert_eq!(port.claim(claim), Err(Fault::ClaimRefused));
        assert_eq!(guard.claim(claim), Err(Fault::ClaimRefused));
        assert_eq!(
            refused_class(claim, &entries),
            Some(EnhancementClass::MachineAltering)
        );
    }
    let mut bench = Bench::power_on(vec![(port, 0)], InputRouter::default()).unwrap();
    assert!(matches!(
        bench.save(),
        Err(SaveError::Seat(SeatIndex(0), StateError::Unsupported))
    ));
    bench
        .apply(BenchEvent::Remove { seat: SeatIndex(0) })
        .unwrap();
    let mut surviving = IntegrityReport::default();
    guard.apply(&mut surviving);
    assert!(guard.has_reference_history());
    for claim in claims {
        assert_eq!(guard.claim(claim), Err(Fault::ClaimRefused));
        assert_eq!(
            refused_class(claim, &entry_list(&[], &surviving)),
            Some(EnhancementClass::MachineAltering)
        );
    }
    assert!(matches!(
        TpbSession::launch(&invalid, None, &mut guard),
        Err(Fault::Configuration)
    ));
}

#[test]
fn field_only_observation_has_no_replay_or_debugger_surface() {
    let mut port = open("noargs");
    assert_eq!(port.info().name, "Test port");
    assert_eq!(port.identity().system, "tpb:Test port");
    assert_eq!(port.identity().media, [1; 32]);
    assert_eq!(port.identity().options, [2; 32]);
    assert_eq!(port.identity().law, [3; 16]);
    assert_eq!(port.rate().numerator, 60000);
    assert_eq!(port.rate().denominator.get(), 1001);
    assert_eq!(*port.caps(), SessionCaps::default());
    assert!(port.options().schema().is_empty());
    assert!(port.options().categories().is_empty());
    assert!(port.options().value("unknown").is_none());
    assert_eq!(port.ports().device(0), Some(1));
    assert_eq!(port.ports().devices(1).len(), 1);
    assert!(port.ports().devices(2).is_empty());
    assert_eq!(port.ports().set_device(0, 1), Ok(()));
    assert_eq!(
        port.ports().set_device(0, 2),
        Err(ControlError::Unsupported)
    );
    assert!(port.media().is_none());
    assert!(port.memory().descriptors().is_empty());
    assert!(port.memory().view(0).is_none());
    assert!(port.levels().is_none());
    assert!(port.probe().is_none());
    assert!(port.layers().is_none());
    assert!(port.execution().is_none());
    assert!(port.manifest().is_none());
    assert!(port.link_end(ConnectorName([0; 8])).is_none());
    assert_eq!(port.digest(), Err(StateError::Unsupported));
    assert_eq!(port.checkpoint(), Err(StateError::Unsupported));
    assert_eq!(
        port.restore(&SeatImage(vec![])),
        Err(StateError::Unsupported)
    );
    let mut out = Capture::default();
    assert_eq!(
        port.turn(TurnBound::Until(Time::default()), &mut out),
        TurnOutcome::Failed(SeatFault::Contract)
    );
    for phase in [ExecutionPhase::Replay, ExecutionPhase::Speculative] {
        assert!(matches!(
            out.run(&mut port, RunControl { phase, ..RUN }),
            RunOutcome::Stopped(_)
        ));
    }
    assert_eq!(port.cut().edge, 0);
    assert!(port.picture().is_none());
    assert_eq!(port.fault(), None);
}

#[test]
fn atomic_batches_dynamic_rasters_pcm_and_power_on_with_held_levels() {
    for mode in ["rgb", "rgba"] {
        let mut port = open(mode);
        let mut out = Capture::default();
        port.admit(&[pad(0, RIGHT | A), pad(1, A)]).unwrap();
        assert_eq!(port.push_event(pad(0, 1)), Err(EventError::Unsupported));
        assert_eq!(
            port.push_event(HostEvent {
                at: Some(Time::default()),
                ..pad(0, 0)
            }),
            Err(EventError::Unsupported)
        );
        assert_eq!(port.reset(ResetKind::Soft), Err(EventError::Unsupported));
        assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        assert_eq!(out.pictures[0], 0x0001_07a7_u32.to_ne_bytes().repeat(2));
        assert_eq!(out.audio.0[0], (0, vec![[-32768, 32767], [0x1234, -2]]));
        assert_eq!(
            port.inspect(None).unwrap()["pads"],
            json!([["Right", "A"], ["A"]])
        );
        assert_eq!(
            port.admit(&[pad(0, 0), reset(), pad(2, 0)]),
            Err(EventError::Unsupported)
        );
        assert_eq!(port.admit(&[reset(), reset()]), Err(EventError::Full));
        assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        assert_eq!(out.pictures[1], 0x0002_07a7_u32.to_ne_bytes());
        assert_eq!(port.av_info().width, 1);
        assert_eq!(out.audio.0.len(), 1);
        port.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(port.frame_count(), 0);
        assert_eq!(port.cut().edge, 2);
        assert!(port.picture().is_none());
        assert_eq!(port.av_info().width, 2);
        assert_eq!(port.inspect(None).unwrap()["pads"], json!([[], []]));
        let muted = RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            ..RUN
        };
        assert_eq!(out.run(&mut port, muted), RunOutcome::FrameDone);
        assert_eq!(port.picture().unwrap().pixels, out.pictures[0]);
        assert_eq!(out.pictures.len(), 2);
        port.release_port(0).unwrap();
        for _ in 0..2 {
            assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        }
        assert_eq!(out.pictures[3], 0x0003_04a7_u32.to_ne_bytes().repeat(2));
        assert_eq!(out.audio.0[1], (2, vec![[-32768, 32767]]));
    }
}

#[test]
fn inspection_and_optional_capabilities_are_read_only_and_refusals_recover() {
    let mut port = open("tier1");
    assert_eq!(port.inspect(None), Err(Fault::Unavailable));
    assert_eq!(
        port.save_state(SAME, &mut Image::default()),
        Err(StateError::Unsupported)
    );
    assert_eq!(
        port.load_state(SAME, StateSource::Bytes(&[])),
        Err(StateError::Unsupported)
    );
    assert_eq!(
        port.turn(TurnBound::Field, &mut Capture::default()),
        TurnOutcome::Reached
    );
    let mut port = open("refuse");
    assert_eq!(
        port.save_state(SAME, &mut Image::default()),
        Err(StateError::Unsupported)
    );
    assert_eq!(port.inspect(Some(&json!(1))), Err(Fault::Configuration));
    assert_eq!(
        port.inspect(Some(&json!("deny"))),
        Err(Fault::Refused("unknown variable".into()))
    );
    assert_eq!(port.inspect(Some(&json!("null"))), Ok(Value::Null));
    let query = json!({"player":1});
    assert_eq!(port.inspect(Some(&query)).unwrap()["query"], query);
    assert_eq!(port.inspect(None).unwrap()["query"], "absent");
    assert_eq!(port.cut().edge, 0);
    assert_eq!(port.fault(), None);
    let mut port = open("missing");
    assert_eq!(port.inspect(None), Err(Fault::Protocol));
    assert_eq!(port.fault(), Some(&Fault::Protocol));
}

#[test]
fn same_instance_restore_recovers_the_saved_raster_and_staged_pads() {
    for mode in ["cached", "full"] {
        let mut port = open(mode);
        let mut out = Capture::default();
        let mut cold = Image::default();
        port.save_state(SAME, &mut cold).unwrap();
        assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        port.push_event(pad(0, A)).unwrap();
        let mut image = Image::default();
        let token = port.save_state(SAME, &mut image).unwrap();
        assert_eq!(token, StateToken::Unmanaged);
        port.release_state(token);
        let src = StateSource::Bytes(&image.0);
        for _ in 0..2 {
            assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        }
        port.release_port(0).unwrap();
        port.load_state(SAME, src).unwrap();
        assert_eq!(port.frame_count(), 1);
        assert_eq!(port.cut().edge, 1);
        assert_eq!(port.picture().unwrap().pixels, out.pictures[0]);
        for _ in 0..2 {
            assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        }
        assert_eq!(out.pictures[1..3], out.pictures[3..5]);
        assert_eq!(out.pictures[3], 0x0002_02a7_u32.to_ne_bytes());
        assert_eq!(out.audio.0[2].1, out.audio.0[1].1);
        assert_eq!(out.audio.0[2].0, 3);
        port.load_state(SAME, StateSource::Bytes(&cold.0)).unwrap();
        assert!(port.picture().is_none());
        assert_eq!(port.cut().edge, 0);
    }
}

#[test]
fn foreign_damaged_and_prior_epoch_buffers_are_refused_locally() {
    let mut port = open("normal");
    let mut image = Image::default();
    port.save_state(SAME, &mut image).unwrap();
    let src = StateSource::Bytes(&image.0);
    for ctx in [
        StateContext::File,
        StateContext::Netplay,
        StateContext::SameBinary,
        StateContext::SameInstanceManaged,
    ] {
        assert_eq!(
            port.save_state(ctx, &mut Image::default()),
            Err(StateError::Unsupported)
        );
        assert_eq!(port.load_state(ctx, src), Err(StateError::Unsupported));
    }
    assert_eq!(
        port.load_state(SAME, StateSource::Managed([0; 16])),
        Err(StateError::Unsupported)
    );
    assert_eq!(
        port.load_state(SAME, StateSource::Bytes(&[])),
        Err(StateError::Invalid)
    );
    let mut corrupt = image.0.clone();
    corrupt[4] ^= 1;
    assert_eq!(
        port.load_state(SAME, StateSource::Bytes(&corrupt)),
        Err(StateError::Incompatible)
    );
    assert_eq!(
        open("normal").load_state(SAME, src),
        Err(StateError::Incompatible)
    );
    port.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(port.load_state(SAME, src), Err(StateError::Incompatible));
    assert_eq!(port.fault(), None);
    assert_eq!(port.inspect(None).unwrap()["frame"], 0);
}

#[test]
fn wrong_restore_or_reset_evidence_retires_the_peer_at_the_old_cut() {
    for mode in ["badload", "badsize", "badreset"] {
        let mut port = open(mode);
        let mut image = Image::default();
        port.save_state(SAME, &mut image).unwrap();
        assert_eq!(
            Capture::default().run(&mut port, RUN),
            RunOutcome::FrameDone
        );
        if mode == "badreset" {
            assert_eq!(port.reset(ResetKind::PowerOn), Err(EventError::Refused));
        } else {
            assert_eq!(
                port.load_state(SAME, StateSource::Bytes(&image.0)),
                Err(StateError::Invalid)
            );
        }
        assert_eq!(port.fault(), Some(&Fault::BadCut));
        assert_eq!(port.cut().edge, 1);
        assert_eq!(port.push_event(pad(0, A)), Err(EventError::Refused));
    }
}

#[test]
fn malformed_hello_and_ambiguous_mappings_do_not_admit_a_reference() {
    let mut run = RunGuard::default();
    for mode in [
        "version",
        "duplicate",
        "features",
        "many",
        "long",
        "wide",
        "fps",
        "speed",
        "channels",
        "rate",
        "format",
        "surplus",
    ] {
        assert!(
            matches!(
                TpbSession::launch(&launch(mode), None, &mut run),
                Err(Fault::Protocol)
            ),
            "{mode}"
        );
    }
    for (port, bit, name) in [
        (0, 7, "key0"),
        (0, 6, "right"),
        (1, 16, "Right"),
        (2, 0, "A"),
        (0, 0, "missing"),
    ] {
        let mut config = launch("normal");
        config.bindings.push(Binding {
            port,
            bit,
            name: name.into(),
        });
        assert!(matches!(
            TpbSession::launch(&config, None, &mut run),
            Err(Fault::Configuration)
        ));
    }
    for timeout in [Duration::ZERO, Duration::from_secs(601)] {
        let mut config = launch("normal");
        config.timeout = timeout;
        assert!(matches!(
            TpbSession::launch(&config, None, &mut run),
            Err(Fault::Configuration)
        ));
    }
    assert!(!run.has_reference_history());
}

#[test]
fn malformed_fields_never_publish_partial_output_or_retry() {
    for mode in [
        "jump",
        "crash",
        "partial",
        "badmagic",
        "oversize",
        "length",
        "alignment",
        "geometry",
        "overflow",
        "badrefusal",
    ] {
        let mut port = open(mode);
        let mut out = Capture::default();
        if mode == "jump" {
            assert_eq!(out.run(&mut port, RUN), RunOutcome::FrameDone);
        }
        let edge = port.cut().edge;
        let old = port.picture().map(|p| p.pixels.to_vec());
        for _ in 0..2 {
            let RunOutcome::Stopped(reason) = out.run(&mut port, RUN) else {
                panic!("{mode}")
            };
            assert_eq!(reason.cut.edge, edge);
            assert!(!reason.field_finalized);
            assert!(!reason.device_errors.is_empty());
            assert_eq!(port.picture().map(|p| p.pixels.to_vec()), old);
        }
        let fault = match mode {
            "jump" => Fault::BadCut,
            "crash" | "partial" => Fault::Disconnected,
            _ => Fault::Protocol,
        };
        assert_eq!(port.fault(), Some(&fault), "{mode}");
        assert_eq!(out.pictures.len() as u64, edge);
        assert_eq!(out.audio.0.len() as u64, edge);
    }
}

fn timed(mode: &str) -> Result<TpbSession, Fault> {
    let mut config = launch(mode);
    config.timeout = Duration::from_secs(2);
    TpbSession::launch(&config, None, &mut RunGuard::default())
}

#[test]
fn deadline_covers_hello_and_blocked_state_write() {
    assert!(matches!(timed("hangopen"), Err(Fault::Timeout)));
    let mut port = timed("hangload").unwrap();
    let mut image = Image::default();
    port.save_state(SAME, &mut image).unwrap();
    assert_eq!(
        port.load_state(SAME, StateSource::Bytes(&image.0)),
        Err(StateError::Invalid)
    );
    assert_eq!(port.fault(), Some(&Fault::Timeout));
}

#[test]
fn diagnostics_cannot_fill_a_pipe_or_grow_without_bound() {
    let mut port = open("stderr");
    assert_eq!(port.inspect(None), Err(Fault::Disconnected));
    let tail = port.stderr();
    assert_eq!(tail.len(), 8192);
    assert!(tail.ends_with(b"END"));
}

// A synthetic in-process machine shares the real scheduler with one TPB1
// reference. It records the whole routed pad at a different field rate.
enum Machine {
    Native { cut: Time, pad: u16 },
    Reference(Box<TpbSession>),
}

impl Seat for Machine {
    fn rate(&self) -> Ratio {
        match self {
            Self::Native { .. } => Ratio {
                numerator: 50,
                denominator: NonZeroU64::MIN,
            },
            Self::Reference(port) => port.rate(),
        }
    }

    fn cut(&self) -> Time {
        match self {
            Self::Native { cut, .. } => *cut,
            Self::Reference(port) => port.cut(),
        }
    }

    fn identity(&self) -> SeatIdentity {
        match self {
            Self::Native { .. } => SeatIdentity {
                system: "synthetic".into(),
                media: [0; 32],
                options: [0; 32],
                law: [0; 16],
            },
            Self::Reference(port) => port.identity(),
        }
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        match self {
            Self::Native { pad, .. } => {
                for event in events {
                    let HostEventKind::Pad { port: 0, buttons } = event.kind else {
                        panic!("unexpected event")
                    };
                    *pad = buttons;
                }
                Ok(())
            }
            Self::Reference(port) => port.admit(events),
        }
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        match self {
            Self::Native { cut, .. } => {
                assert_eq!(bound, TurnBound::Field);
                cut.edge += 1;
                TurnOutcome::Reached
            }
            Self::Reference(port) => port.turn(bound, out),
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        Err(StateError::Unsupported)
    }

    fn restore(&mut self, _: &SeatImage) -> Result<(), StateError> {
        Err(StateError::Unsupported)
    }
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
            pads: vec![RIGHT | A],
            direct: vec![],
        }
    }

    fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
        &mut self.captures[usize::from(seat.0)]
    }
}

const PORT: SeatIndex = SeatIndex(0);
const NATIVE: SeatIndex = SeatIndex(1);

fn mixed(port: TpbSession) -> Bench<Machine> {
    let router = InputRouter::new(vec![Route::Mirror {
        seats: vec![(PORT, 0), (NATIVE, 0)],
    }]);
    let native = Machine::Native {
        cut: Time::default(),
        pad: 0,
    };
    Bench::power_on(
        vec![(Machine::Reference(Box::new(port)), 0), (native, 0)],
        router,
    )
    .unwrap()
}

#[test]
fn bench_mirrors_one_sample_orders_unequal_grids_and_releases_a_held_port() {
    let mut bench = mixed(open("normal"));
    let mut host = Host::default();
    for seat in [PORT, NATIVE] {
        let report = bench.step(&mut host).unwrap();
        assert_eq!(report.start, Instant::ZERO);
        assert_eq!(report.seat, seat);
        assert_eq!(report.end, TurnEnd::Complete);
        assert!(report.refused.is_empty());
    }
    assert_eq!(host.polls, 1);
    assert!(matches!(bench.seat(NATIVE), Some(Machine::Native { pad, .. }) if *pad == RIGHT | A));
    assert_eq!(
        host.captures[0].pictures[0],
        0x0001_03a7_u32.to_ne_bytes().repeat(2)
    );
    assert_eq!(host.captures[0].audio.0[0].1[1], [0x1234, -2]);
    for tick in 1..=2 {
        let first = bench.step(&mut host).unwrap();
        assert_eq!(first.seat, PORT);
        assert_eq!(first.start.seconds(), (tick * 1001, 60000));
        let second = bench.step(&mut host).unwrap();
        assert_eq!(second.seat, NATIVE);
        assert_eq!(second.start.seconds(), (tick, 50));
    }
    let before = bench.next_turn().unwrap();
    assert_eq!(before.0, PORT);
    bench
        .apply(BenchEvent::Reset {
            seat: PORT,
            kind: ResetKind::PowerOn,
        })
        .unwrap();
    assert_eq!(bench.next_turn().unwrap(), before);
    bench.apply(BenchEvent::Hold { seats: vec![PORT] }).unwrap();
    assert!(
        bench
            .apply(BenchEvent::Route {
                player: 0,
                route: Route::DISCONNECTED
            })
            .unwrap()
            .is_empty()
    );
    assert_eq!(bench.step(&mut host).unwrap().seat, NATIVE);
    bench
        .apply(BenchEvent::Release { seats: vec![PORT] })
        .unwrap();
    // Release rounds 4/50 s up to the fifth tick of the reference.
    assert_eq!(bench.step(&mut host).unwrap().seat, NATIVE);
    let resumed = bench.step(&mut host).unwrap();
    assert_eq!(resumed.seat, PORT);
    assert_eq!(resumed.start.seconds(), (5005, 60000));
    assert_eq!(resumed.end, TurnEnd::Complete);
    assert_eq!(
        host.captures[0].pictures[3],
        0x0001_00a7_u32.to_ne_bytes().repeat(2)
    );
    assert!(matches!(
        bench.seat(NATIVE),
        Some(Machine::Native { pad: 0, .. })
    ));
}

#[test]
fn crash_or_timeout_faults_only_the_reference_and_removal_resumes_the_bench() {
    for mode in ["crash", "hang"] {
        let mut bench = mixed(timed(mode).unwrap());
        let mut host = Host::default();
        let report = bench.step(&mut host).unwrap();
        assert!(matches!(
            report.end,
            TurnEnd::Failed(SeatFault::Reported(_))
        ));
        assert_eq!(bench.status(), BenchStatus::Faulted(PORT));
        let Some(Machine::Reference(port)) = bench.seat(PORT) else {
            panic!("missing port")
        };
        let expected = if mode == "hang" {
            Fault::Timeout
        } else {
            Fault::Disconnected
        };
        assert_eq!(port.fault(), Some(&expected));
        assert_eq!(port.cut().edge, 0);
        assert!(host.captures[0].pictures.is_empty());
        assert!(host.captures[0].audio.0.is_empty());
        bench.apply(BenchEvent::Remove { seat: PORT }).unwrap();
        assert_eq!(bench.step(&mut host).unwrap().end, TurnEnd::Complete);
        assert_eq!(bench.seat(NATIVE).unwrap().cut().edge, 1);
    }
}
