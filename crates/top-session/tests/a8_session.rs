// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS native session contracts using project-authored guest code.

use std::num::{NonZeroU8, NonZeroU64};

use top_core::{
    a8::{BoardProfile, Config, ControllerKind, InputError, Model, RomImages, VideoStandard},
    cartridge::a8::{Fact, Scheme, resolve},
};
use top_host_api::{
    A8FaultKind, A8Storage, A5200EventDetail, A5200SlotOwner, AddressSpace, AudioSink, BeamTarget,
    CoreSession, DebugError, DeviceInput, DevicePath, Effect, EffectSink, EventError,
    ExecutionPhase, FrameOutputs, GtiaRenderOptions, GunInput, HostEvent, HostEventKind, KeySet,
    LastWriter, PcmBatch, PokeyMix, PortSet, Probe, ResetKind, Rule, RuleOptions, RuleSelector,
    RuleTrigger, RunControl, RunOutcome, SourceId, StateContext, StateError, StepUnit, StopDetail,
    StopReason, Time, VideoOut, WriterOrigin, a8,
};
use top_session::{
    FrameDigests, IntegrityClaim,
    a8::{
        A8_ASPECT_KEY, A8_CROP_KEY, A8_RUN_AHEAD_KEY, A8Boot, A8Crop, A8EventError,
        A8FirmwareOrigin, A8MovieError, A8Operation, A8Refusal, A8RefusalReason, A8Seed, A8Session,
        ConsoleContact, a8_pal_colour,
    },
};

const FILE: StateContext = StateContext::File;
const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const STOCK: A8FirmwareOrigin = A8FirmwareOrigin::Stock {
    sources: [Some([1; 32]), None, None],
};

fn firmware(extra: u8) -> RomImages {
    // SEI keeps the witness independent of its synthetic interrupt vectors.
    // Read CCTL to select bank 3, set a visible background and program a
    // volume-only POKEY channel. Then sample CONSOL and the jack 0 trigger.
    const ENTRY: u16 = 0xd800;
    let mut code = vec![
        0x78, 0xad, 0x03, 0xd5, // SEI; select cartridge bank 3.
        0xa9, 0x36, 0x8d, 0x1a, 0xd0, // COLBK.
        0xa9, 0x03, 0x8d, 0x0f, 0xd2, // SKCTL.
        0xa9, 0x1f, 0x8d, 0x01, 0xd2, // AUDC1.
        0xa9, 0x04, 0x8d, 0x02, 0xd3, // PIA control A: read port levels.
    ];
    let [lo, hi] = (ENTRY + u16::try_from(code.len()).unwrap()).to_le_bytes();
    code.extend_from_slice(&[
        0xad, 0x1f, 0xd0, 0x85, 0x80, // CONSOL.
        0xad, 0x10, 0xd0, 0x85, 0x81, // TRIG0.
        0xad, 0x00, 0xa0, 0x85, 0x83, // Read selected cartridge bank.
        0xe6, 0x82, // Guest overwrites a RAM freeze between cuts.
        0x4c, lo, hi,
    ]);
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x1000] = extra;
    os[0x3ffc..0x3ffe].copy_from_slice(&ENTRY.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    }
}

fn config(video: VideoStandard) -> A8Boot {
    let mut config = Config {
        profile: BoardProfile::new(Model::Xegs, video, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    A8Boot {
        config,
        ..A8Boot::default()
    }
}

fn build(
    boot: A8Boot,
    origin: A8FirmwareOrigin,
    firmware_byte: u8,
    cart_byte: Option<u8>,
    catalogued: bool,
) -> A8Session {
    let payload = cart_byte.map(|base| {
        (0..0x1_0000_usize)
            .map(|offset| base + (offset / 0x2000).to_le_bytes()[0])
            .collect::<Vec<_>>()
    });
    let cart = payload.as_deref().map(|bytes| {
        let type_id = Scheme::Williams64.cart_type();
        let explicit = resolve(bytes, Some(type_id), &[]).unwrap();
        if catalogued {
            resolve(
                bytes,
                None,
                &[Fact {
                    sha1: explicit.sha1,
                    payload_len: bytes.len(),
                    type_id,
                }],
            )
            .unwrap()
        } else {
            explicit
        }
    });
    A8Session::boot(
        boot,
        firmware(firmware_byte),
        origin,
        cart.as_ref(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn session(video: VideoStandard) -> A8Session {
    build(config(video), A8FirmwareOrigin::Test, 0, Some(0x40), false)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Output {
    first: Option<u64>,
    pcm: Vec<[i16; 2]>,
    pixels: Vec<u8>,
    index: Option<u64>,
    digests: Option<FrameDigests>,
}
impl AudioSink for Output {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(self.first, None, "one audio delivery per completed field");
        self.first = Some(batch.first);
        self.pcm.extend_from_slice(batch.frames);
    }
}
struct Effects;
impl EffectSink for Effects {
    fn stage(&mut self, effect: Effect) {
        panic!("unexpected XEGS effect: {effect:?}");
    }
}

fn run(machine: &mut A8Session, limit: Option<u64>, phase: ExecutionPhase) -> (RunOutcome, Output) {
    let mut audio = Output::default();
    let mut effects = Effects;
    let (result, pixels, index) = {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        let ctl = RunControl { phase, ..RETAIN };
        let result = if let Some(tick) = limit {
            machine.run_frame_to(Some(Time::md(tick)), ctl, &mut out)
        } else {
            machine.run_unpaced_frame(ctl, &mut out).unwrap()
        };
        match out.video {
            VideoOut::Software(frame) => (
                result,
                frame.pixels.to_vec(),
                frame.field.map(|field| field.index),
            ),
            VideoOut::None => (result, Vec::new(), None),
            _ => panic!("expected software output"),
        }
    };
    audio.pixels = pixels;
    audio.index = index;
    audio.digests = machine.digests();
    (result, audio)
}

fn frame(machine: &mut A8Session) -> Output {
    let (outcome, output) = run(machine, None, ExecutionPhase::Retained);
    assert_eq!(outcome, RunOutcome::FrameDone);
    output
}

fn peek(session: &A8Session, address: u16) -> u8 {
    session
        .machine()
        .machine()
        .peek(session.cut().edge, address)
        .value
}

fn event(tick: u64, input: a8::Input) -> HostEvent {
    HostEvent {
        at: Some(Time::md(tick)),
        kind: HostEventKind::Atari8Bit(input),
    }
}

fn trigger(tick: u64) -> HostEvent {
    event(
        tick,
        a8::Input::Joystick(a8::JoystickInput {
            port: 0,
            up: true,
            down: false,
            left: false,
            right: false,
            trigger: true,
        }),
    )
}

fn attach(tick: u64, port: u8, device: a8::Controller) -> HostEvent {
    event(tick, a8::Input::Attach { port, device })
}

#[test]
fn continuous_split_checkpoint_and_file_restore_match_on_both_standards() {
    for video in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let mut straight = session(video);
        let mut split = session(video);
        for machine in [&mut straight, &mut split] {
            machine
                .push_events(&[trigger(151), attach(151, 0, a8::Controller::Joystick)])
                .unwrap();
        }
        let first = frame(&mut straight);
        assert!(first.digests.is_some());
        assert_eq!(first.first, Some(0));
        assert!(first.pcm.iter().flatten().any(|&value| value != 0));
        let expected = a8_pal_colour(0x36).to_ne_bytes();
        assert!(first.pixels.chunks_exact(4).any(|pixel| pixel == expected));
        for cut in [1, 150, 151, 152, 100_007] {
            let (outcome, output) = run(&mut split, Some(cut), ExecutionPhase::Retained);
            let RunOutcome::Stopped(reason) = outcome else {
                panic!("missed stop at {cut}");
            };
            assert_eq!(reason.cut, Time::md(cut));
            assert_eq!(output, Output::default());
        }
        let mut middle = split.checkpoint().unwrap();
        assert_eq!(frame(&mut split), first);
        split.restore_checkpoint(&mut middle).unwrap();
        assert_eq!(frame(&mut split), first);
        let saved = straight.save_bytes(FILE).unwrap();
        assert_eq!(split.save_bytes(FILE).unwrap(), saved);
        assert_eq!(peek(&straight, 0xa000), 0x43);
        assert_eq!(peek(&straight, 0x81), 0);

        let next = frame(&mut straight);
        assert!(next.digests.is_some());
        let next_file = straight.save_bytes(FILE).unwrap();
        let mut restored = session(video);
        assert_eq!(peek(&restored, 0xa000), 0x40);
        restored.load_bytes(FILE, &saved).unwrap();
        assert_eq!(peek(&restored, 0xa000), 0x43);
        assert_eq!(frame(&mut restored), next);
        assert_eq!(restored.save_bytes(FILE).unwrap(), next_file);
    }
}

#[test]
fn live_picture_options_shape_the_picture_and_leave_the_machine_alone() {
    let option = |key: &str, value: &str| HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        },
    };
    let mut plain = session(VideoStandard::Ntsc);
    let mut shaped = session(VideoStandard::Ntsc);
    for (key, value) in [
        (A8_ASPECT_KEY, "square"),
        (A8_CROP_KEY, "full"),
        (A8_RUN_AHEAD_KEY, "1"),
    ] {
        shaped.push_event(option(key, value)).unwrap();
        assert!(shaped.push_event(option(key, "sideways")).is_err(), "{key}");
    }
    let info = shaped.av_info();
    assert_eq!(info.aspect.numerator, u64::from(info.width));
    assert_eq!(info.aspect.denominator.get(), u64::from(info.height));
    assert_eq!((info.width, info.height), (376, 240));
    assert_eq!((plain.av_info().width, plain.av_info().height), (336, 240));
    // The options are presentation only: both machines hold the same state.
    frame(&mut plain);
    frame(&mut shaped);
    assert_eq!(
        shaped.save_bytes(FILE).unwrap(),
        plain.save_bytes(FILE).unwrap()
    );
}

/// Run to the next stop. Returns its cut and whether the instruction is still
/// pending. A fetch slot that opens on the edge completing the previous CPU
/// cycle is cut one tick later, after that completion, so it is not pending.
/// A slot that follows a stolen cycle is cut at its own edge.
fn stop_at_pc(session: &mut A8Session, pc: u32) -> (Time, bool) {
    let (result, output) = run(session, None, ExecutionPhase::Retained);
    let RunOutcome::Stopped(reason) = result else {
        panic!("SALLY did not stop");
    };
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].detail, StopDetail::Instruction { pc });
    let stop = &reason.stops[0];
    assert_eq!(
        reason.cut.edge,
        stop.at.edge + u64::from(!stop.pending),
        "pending: {}",
        stop.pending
    );
    assert!(reason.cut.edge > 0 && reason.cut.edge < reason.field_target.edge);
    assert_eq!(output, Output::default());
    (reason.cut, stop.pending)
}

#[test]
fn restoring_a_sally_stop_resumes_once_and_preserves_output_and_state() {
    let mut straight = session(VideoStandard::Ntsc);
    assert_eq!(straight.av_info().max_height, 262);
    let expected = frame(&mut straight);
    let state = straight.save_bytes(FILE).unwrap();

    let mut observed = session(VideoStandard::Ntsc);
    observed.inspect(Some(0xd810)).unwrap();
    let (cut, _) = stop_at_pc(&mut observed, 0xd810);
    let journal = observed.observer_journal().to_vec();
    assert!(!journal.is_empty());
    let mut checkpoint = observed.checkpoint().unwrap();

    assert_eq!(frame(&mut observed), expected);
    assert_eq!(observed.save_bytes(FILE).unwrap(), state);
    observed.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(observed.cut(), cut);
    assert_eq!(observed.observer_journal(), journal);
    assert_eq!(frame(&mut observed), expected);
    assert_eq!(observed.save_bytes(FILE).unwrap(), state);
}

#[test]
fn a_sally_stop_remains_armed_for_the_next_execution() {
    const LOOP: u32 = 0xd818;
    let mut observed = session(VideoStandard::Ntsc);
    observed.inspect(Some(0xd818)).unwrap();
    let mut previous = stop_at_pc(&mut observed, LOOP);
    let mut kinds = [false; 2];
    // Refresh DMA delays some fetches of the loop, so both kinds of cut occur.
    for _ in 0..64 {
        let (cut, pending) = previous;
        let mut checkpoint = observed.checkpoint().unwrap();
        let next = stop_at_pc(&mut observed, LOOP);
        assert!(cut.edge + 1 < next.0.edge, "stopped twice at {cut:?}");
        observed.restore_checkpoint(&mut checkpoint).unwrap();
        assert_eq!(observed.cut(), cut);
        assert_eq!(
            stop_at_pc(&mut observed, LOOP),
            next,
            "pending: {pending}, restored at {cut:?}"
        );
        kinds[usize::from(pending)] = true;
        previous = next;
    }
    assert_eq!(kinds, [true; 2], "both cut kinds must be exercised");
}

/// The desktop asks for this to leave a key alone that the power-on holds.
#[test]
fn a_queued_console_release_is_reported_and_survives_a_state() {
    let mut machine = session(VideoStandard::Ntsc);
    let release = event(
        5_000_000,
        a8::Input::Console {
            key: a8::ConsoleKey::Option,
            pressed: false,
        },
    );
    let contact = |machine: &A8Session| {
        let [start, select, option] = machine.console_contacts();
        assert_eq!([start, select], [ConsoleContact::default(); 2]);
        (option.pressed, option.releasing)
    };
    // This power-on holds Option to switch BASIC off, and nobody releases it.
    assert_eq!(contact(&machine), (true, false));
    // A tick inside the third field.
    machine.push_events(&[release]).unwrap();
    frame(&mut machine);
    assert_eq!(contact(&machine), (true, true));
    let state = machine.save_bytes(FILE).unwrap();
    while machine.cut().edge < 5_000_000 {
        frame(&mut machine);
    }
    frame(&mut machine);
    assert_eq!(contact(&machine), (false, false));
    machine.load_bytes(FILE, &state).unwrap();
    assert_eq!(contact(&machine), (true, true));
}

#[test]
fn rewind_replays_pending_levels_and_prediction_is_disposable() {
    let mut plain = session(VideoStandard::Ntsc);
    let mut ahead = session(VideoStandard::Ntsc);
    let depth = NonZeroU8::MIN;
    ahead.set_run_ahead(Some(depth)).unwrap();
    ahead.configure_rewind(3).unwrap();
    let tick = 2_550_000;
    let inputs = [trigger(tick), attach(tick, 0, a8::Controller::Joystick)];
    plain.push_events(&inputs).unwrap();
    ahead.push_events(&inputs).unwrap();

    let first = frame(&mut plain);
    let predicted = frame(&mut ahead);
    ahead.capture_rewind().unwrap().unwrap();
    assert_eq!(first.digests, predicted.digests);
    assert_eq!(first.pcm, predicted.pcm);
    let history = [plain.machine(), ahead.machine()].map(|machine| {
        let stamp = machine.history_stamp();
        (
            stamp.cut(),
            stamp.epoch(),
            stamp.admissions(),
            stamp.instance(),
        )
    });
    assert_eq!(history[0], history[1]);
    assert_eq!(
        plain.save_bytes(FILE).unwrap(),
        ahead.save_bytes(FILE).unwrap()
    );
    assert_eq!(peek(&ahead, 0x81), 1);
    let second = frame(&mut plain);
    assert_eq!(predicted.index, second.index);
    assert_ne!(predicted.index, first.index);
    assert_eq!(predicted.pixels, second.pixels);
    ahead.set_run_ahead(None).unwrap();
    assert_eq!(frame(&mut ahead), second);
    ahead.capture_rewind().unwrap().unwrap();
    assert_eq!(peek(&ahead, 0x81), 0);
    assert_eq!(ahead.rewind_available(), 2);
    ahead.rewind(1).unwrap();
    assert_eq!(peek(&ahead, 0x81), 1);
    assert_eq!(frame(&mut ahead), second);
}

#[test]
fn state_identity_refusals_leave_the_live_cut_and_state_intact() {
    let mut source = session(VideoStandard::Ntsc);
    frame(&mut source);
    let original = source.save_bytes(FILE).unwrap();
    let mut wrong_machine = original.clone();
    wrong_machine[0] ^= 1;
    assert_eq!(
        source.load_bytes(FILE, &wrong_machine),
        Err(StateError::Incompatible)
    );

    let mut other_ports = config(VideoStandard::Ntsc);
    other_ports.ports[0] = ControllerKind::Joystick;
    let ntsc = config(VideoStandard::Ntsc);
    for (boot, firmware_byte, cartridge_byte) in [
        (ntsc, 1, Some(0x40)),
        (ntsc, 0, Some(0x60)),
        (ntsc, 0, None),
        (other_ports, 0, Some(0x40)),
        (config(VideoStandard::Pal), 0, Some(0x40)),
    ] {
        let mut destination = build(
            boot,
            A8FirmwareOrigin::Test,
            firmware_byte,
            cartridge_byte,
            false,
        );
        let before = destination.save_bytes(FILE).unwrap();
        assert_eq!(
            destination.load_bytes(FILE, &original),
            Err(StateError::Incompatible)
        );
        assert_eq!(destination.cut(), Time::md(0));
        assert_eq!(destination.save_bytes(FILE).unwrap(), before);
    }
}

#[test]
fn rejected_batch_leaves_both_queues_intact_and_attach_precedes_levels() {
    let mut machine = session(VideoStandard::Ntsc);
    machine.begin_movie().unwrap();
    let before = machine.save_bytes(FILE).unwrap();
    let option = event(
        90,
        a8::Input::Console {
            key: a8::ConsoleKey::Option,
            pressed: true,
        },
    );
    assert_eq!(
        machine.push_events(&[option, attach(90, 2, a8::Controller::Joystick)]),
        Err(A8EventError::Machine(InputError::Port)),
    );
    let foreign = HostEvent {
        at: Some(Time::pce(90)),
        kind: HostEventKind::Reset(ResetKind::Soft),
    };
    assert_eq!(
        machine.push_events(&[foreign]),
        Err(A8EventError::Timestamp)
    );
    let overfull = vec![trigger(90); 65];
    assert_eq!(
        machine.push_events(&overfull),
        Err(A8EventError::Machine(InputError::QueueFull))
    );
    assert_eq!(machine.save_bytes(FILE).unwrap(), before);
    machine
        .push_events(&[trigger(90), attach(90, 0, a8::Controller::Joystick)])
        .unwrap();
    frame(&mut machine);
    assert_eq!(peek(&machine, 0x81), 0);
    assert_eq!(PortSet::device(&machine, 0), Some(1));
    let movie = machine.finish_movie().unwrap().unwrap();
    assert_eq!(movie.events.len(), 2);
    for (ordinal, entry) in movie.events.iter().enumerate() {
        assert_eq!(entry.ordinal, ordinal);
        assert_eq!(entry.batch, 0);
        assert_eq!(entry.accepted.tick, 0);
    }
}

#[test]
fn declared_levels_act_at_the_cut_and_play_back_with_the_pointer() {
    let boot = A8Boot {
        ports: [ControllerKind::Joystick, ControllerKind::LightGun],
        ..config(VideoStandard::Ntsc)
    };
    let start = || build(boot, A8FirmwareOrigin::Test, 0, Some(0x40), false);
    let mut machine = start();
    let path = DevicePath::port(0);
    let stick = DeviceInput {
        actions: 1,
        ..DeviceInput::default()
    };
    let device = |at, input| HostEvent {
        at,
        kind: HostEventKind::Device { path, input },
    };
    let before = machine.device_state(path);
    machine.begin_movie().unwrap();
    assert_eq!(
        machine.push_event(device(Some(Time::md(1)), stick)),
        Err(EventError::Refused),
    );
    let invalid = DeviceInput {
        actions: 1 << 31,
        ..stick
    };
    assert_eq!(
        machine.push_event(device(None, invalid)),
        Err(EventError::Refused)
    );
    assert_eq!(
        machine.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 1
            }
        }),
        Err(EventError::Unsupported),
    );
    assert_eq!(machine.device_state(path), before);
    machine.push_event(device(None, stick)).unwrap();
    assert_eq!(machine.device_state(path), Some(stick));
    machine
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Gun {
                port: 1,
                secondary: false,
                input: GunInput {
                    x: 94,
                    y: 120,
                    offscreen: false,
                    buttons: 1,
                },
            },
        })
        .unwrap();
    frame(&mut machine);

    let movie = machine.finish_movie().unwrap().unwrap();
    assert_eq!(movie.events.len(), 2);
    let mut replay = start();
    replay.start_movie(movie, false).unwrap();
    frame(&mut replay);
    assert!(replay.movie_finished());
    assert_eq!(
        replay.save_bytes(FILE).unwrap(),
        machine.save_bytes(FILE).unwrap()
    );
}

#[test]
fn xegs_keyboard_levels_validate_restore_and_replay_like_individual_switches() {
    let path = DevicePath::CONSOLE;
    let keys = |down| HostEvent {
        at: None,
        kind: HostEventKind::Keys { path, down },
    };
    let chord = KeySet::EMPTY.with(0x42).with(0x40).with(0x3f);
    let mut machine = session(VideoStandard::Ntsc);
    assert_eq!(machine.keys(path), None);
    assert_eq!(
        machine.push_event(keys(chord)),
        Err(EventError::Unsupported)
    );

    let mut old = session(VideoStandard::Ntsc);
    machine.begin_movie().unwrap();
    old.begin_movie().unwrap();
    for target in [&mut machine, &mut old] {
        target
            .push_event(event(0, a8::Input::KeyboardConnected(true)))
            .unwrap();
        frame(target);
        assert_eq!(target.keys(path), Some(&top_session::a8::KEYBOARD));
        assert_eq!(target.key_state(path), Some(KeySet::EMPTY));
    }
    let before = machine.save_bytes(FILE).unwrap();
    let wrong = HostEventKind::Keys {
        path: DevicePath::port(0),
        down: chord,
    };
    assert_eq!(
        machine.push_event(HostEvent {
            at: None,
            kind: wrong
        }),
        Err(EventError::Unsupported)
    );
    let future = HostEvent {
        at: Some(Time::md(machine.cut().edge + 1)),
        ..keys(chord)
    };
    assert_eq!(machine.push_event(future), Err(EventError::Refused));
    assert_eq!(
        machine.push_events(&[keys(chord), keys(chord.with(3))]),
        Err(A8EventError::Declared(EventError::Refused))
    );
    assert_eq!(machine.save_bytes(FILE).unwrap(), before);

    machine.push_event(keys(chord)).unwrap();
    assert_eq!(machine.key_state(path), Some(chord));
    for position in [
        a8::keyboard::Position::Shift,
        a8::keyboard::Position::Control,
        a8::keyboard::Position::HomeRow(0),
    ] {
        old.push_event(event(
            old.cut().edge,
            a8::keyboard::by_position(position, true).unwrap(),
        ))
        .unwrap();
    }
    frame(&mut machine);
    frame(&mut old);
    let saved = machine.save_bytes(FILE).unwrap();
    assert_eq!(old.save_bytes(FILE).unwrap(), saved);
    for source in [&mut machine, &mut old] {
        let movie = source.finish_movie().unwrap().unwrap();
        let mut replay = session(VideoStandard::Ntsc);
        replay.start_movie(movie, false).unwrap();
        frame(&mut replay);
        frame(&mut replay);
        assert!(replay.movie_finished());
        assert_eq!(replay.save_bytes(FILE).unwrap(), saved);
    }
    machine.push_event(keys(KeySet::EMPTY)).unwrap();
    assert_eq!(machine.key_state(path), Some(KeySet::EMPTY));
    machine.load_bytes(FILE, &saved).unwrap();
    assert_eq!(machine.key_state(path), Some(chord));
    machine
        .push_event(event(
            machine.cut().edge,
            a8::Input::KeyboardConnected(false),
        ))
        .unwrap();
    frame(&mut machine);
    assert_eq!(machine.key_state(path), None);
}

fn aim(tick: u64, x: u8, y: u8) -> HostEvent {
    event(
        tick,
        a8::Input::LightGun(a8::LightGunInput {
            port: 1,
            x,
            y,
            offscreen: false,
            trigger: true,
        }),
    )
}

/// PENH and PENV.
fn pen(session: &A8Session) -> [u8; 2] {
    [peek(session, 0xd40c), peek(session, 0xd40d)]
}

#[test]
fn a_light_gun_latches_the_beam_alike_in_every_execution_form() {
    let gun = [attach(151, 1, a8::Controller::LightGun), aim(151, 128, 128)];
    let mut straight = session(VideoStandard::Ntsc);
    let dark = pen(&straight);
    let mut split = session(VideoStandard::Ntsc);
    let mut observed = session(VideoStandard::Ntsc);
    // Instrumented execution clocks GTIA one color at a time.
    observed.inspect(Some(0xffff)).unwrap();
    straight.begin_movie().unwrap();
    for machine in [&mut straight, &mut split, &mut observed] {
        machine.push_events(&gun).unwrap();
    }

    let first = frame(&mut straight);
    // The background is lit, so the first aperture row, 130, qualifies.
    assert_eq!(pen(&straight), [128 + 43, 130 / 2]);
    assert_eq!(PortSet::device(&straight, 1), Some(3));
    let saved = straight.save_bytes(FILE).unwrap();
    assert_eq!(frame(&mut observed), first);
    assert_eq!(observed.save_bytes(FILE).unwrap(), saved);
    // Cut through the lit rows and the pulse, restoring at every cut.
    for cut in (1..2_500_000).step_by(8_191) {
        let (outcome, _) = run(&mut split, Some(cut), ExecutionPhase::Retained);
        assert!(matches!(outcome, RunOutcome::Stopped(_)));
        let mut here = split.checkpoint().unwrap();
        split.restore_checkpoint(&mut here).unwrap();
    }
    assert_eq!(frame(&mut split), first);
    assert_eq!(split.save_bytes(FILE).unwrap(), saved);

    // The latch holds off screen, and follows a new aim into the next line.
    let away = event(
        straight.cut().edge,
        a8::Input::LightGun(a8::LightGunInput {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: false,
        }),
    );
    straight.push_events(&[away]).unwrap();
    frame(&mut straight);
    assert_eq!(pen(&straight), [128 + 43, 130 / 2]);
    let cut = straight.cut().edge;
    straight.push_events(&[aim(cut, 200, 100)]).unwrap();
    frame(&mut straight);
    assert_eq!(pen(&straight), [200 + 43 - 228, 103 / 2]);
    assert_ne!(pen(&straight), dark);

    let movie = straight.finish_movie().unwrap().unwrap();
    let mut replay = session(VideoStandard::Ntsc);
    replay.start_movie(movie, false).unwrap();
    for _ in 0..3 {
        frame(&mut replay);
    }
    assert!(replay.movie_finished());
    assert_eq!(
        replay.save_bytes(FILE).unwrap(),
        straight.save_bytes(FILE).unwrap()
    );
}

#[test]
fn an_aim_outside_the_picture_is_refused() {
    let mut machine = session(VideoStandard::Ntsc);
    let cut = machine.cut().edge;
    for (x, y) in [(33, 128), (223, 128), (128, 7), (128, 249)] {
        assert_eq!(
            machine.push_events(&[aim(cut, x, y)]),
            Err(A8EventError::Unsupported)
        );
    }
}

#[test]
fn replay_reproduces_reset_power_cycle_and_event_admission_after_a_split() {
    let mut record = session(VideoStandard::Ntsc);
    record.begin_movie().unwrap();
    let first = frame(&mut record);
    assert_eq!(peek(&record, 0xa000), 0x43);
    record.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(record.cut(), Time::md(0));
    assert_eq!(peek(&record, 0xa000), 0x40);
    let (result, _) = run(&mut record, Some(20_001), ExecutionPhase::Retained);
    assert!(matches!(result, RunOutcome::Stopped(_)));
    record.inspect(None).unwrap();
    record.reset(ResetKind::Soft).unwrap();
    record
        .push_events(&[
            event(
                31_008,
                a8::Input::Console {
                    key: a8::ConsoleKey::Start,
                    pressed: true,
                },
            ),
            event(31_009, a8::Input::KeyboardConnected(true)),
            event(31_010, a8::keyboard::by_character('A', true).unwrap()),
            event(
                31_011,
                a8::Input::Paddles(a8::PaddleInput {
                    port: 1,
                    positions: [6, 250],
                    buttons: [true, false],
                }),
            ),
            attach(31_011, 1, a8::Controller::Paddles),
        ])
        .unwrap();
    let second = frame(&mut record);
    assert!(
        record
            .observer_journal()
            .iter()
            .any(|probe| { matches!(probe, top_core::ProbeEvent::Insn { pc: 0xd800, .. }) }),
        "System Reset must take the guest back through its reset vector"
    );
    assert_eq!(peek(&record, 0xd012), 1);
    assert_eq!(peek(&record, 0xd209), 0x3f);
    assert_eq!(peek(&record, 0xd300) & 0xc0, 0x80);
    assert_eq!(peek(&record, 0x80) & 1, 0);
    let saved = record.save_bytes(FILE).unwrap();
    let movie = record.finish_movie().unwrap().unwrap();
    assert_eq!(movie.events[1].accepted.tick, 20_001);
    assert_eq!(movie.events[1].accepted.generation, 1);

    let mut replay = session(VideoStandard::Ntsc);
    replay.start_movie(movie, false).unwrap();
    assert_eq!(frame(&mut replay), first);
    assert_eq!(frame(&mut replay), second);
    assert!(replay.movie_finished());
    assert_eq!(replay.save_bytes(FILE).unwrap(), saved);
}

fn refusal(claim: IntegrityClaim, reason: A8RefusalReason) -> Result<(), A8Refusal> {
    Err(A8Refusal {
        claim: Some(claim),
        reason,
    })
}

#[test]
fn claim_entry_refusals_leave_the_machine_unchanged() {
    let mut boot = config(VideoStandard::Ntsc);
    boot.seed = A8Seed::User(123);
    let machine = build(boot, STOCK, 0, Some(0x40), false);
    let before = machine.save_bytes(FILE).unwrap();
    assert_eq!(
        machine.enter_integrity_claim(IntegrityClaim::Hardcore),
        refusal(
            IntegrityClaim::Hardcore,
            A8RefusalReason::CartridgeProvenance
        )
    );
    let catalogued = build(boot, STOCK, 0, Some(0x40), true);
    assert_eq!(
        catalogued.enter_integrity_claim(IntegrityClaim::Ranked),
        refusal(IntegrityClaim::Ranked, A8RefusalReason::UserSeed)
    );
    let eligible = build(config(VideoStandard::Ntsc), STOCK, 0, Some(0x40), true);
    assert_eq!(
        eligible.enter_integrity_claim(IntegrityClaim::Ranked),
        refusal(
            IntegrityClaim::Ranked,
            A8RefusalReason::RequiresApprovedDriver
        )
    );
    assert_eq!(
        machine.enter_integrity_claim(IntegrityClaim::Verify),
        refusal(IntegrityClaim::Verify, A8RefusalReason::RequiresMovie)
    );
    let synthetic = session(VideoStandard::Ntsc);
    assert_eq!(
        synthetic.enter_integrity_claim(IntegrityClaim::Verify),
        refusal(IntegrityClaim::Verify, A8RefusalReason::Firmware)
    );
    assert_eq!(machine.save_bytes(FILE).unwrap(), before);
}

#[test]
fn verify_checks_dispatch_and_movie_entry_is_atomic() {
    let mut boot = config(VideoStandard::Ntsc);
    boot.seed = A8Seed::User(123);
    let mut machine = build(boot, STOCK, 0, Some(0x40), false);
    let before = machine.save_bytes(FILE).unwrap();
    let mut recorder = build(boot, STOCK, 0, Some(0x40), false);
    recorder.begin_movie().unwrap();
    recorder
        .push_events(&[trigger(90), attach(90, 0, a8::Controller::Joystick)])
        .unwrap();
    let frame_one = frame(&mut recorder);
    let movie = recorder.finish_movie().unwrap().unwrap();
    let mut bad = movie.clone();
    bad.events[1].ordinal = 0;
    assert_eq!(machine.start_movie(bad, true), Err(A8MovieError::Invalid));
    assert_eq!(machine.save_bytes(FILE).unwrap(), before);
    assert_eq!(machine.active_integrity_claim(), None);
    machine.start_movie(movie, true).unwrap();
    assert_eq!(
        machine.active_integrity_claim(),
        Some(IntegrityClaim::Verify)
    );
    for (operation, reason) in [
        (A8Operation::LiveInput, A8RefusalReason::RequiresSealedInput),
        (
            A8Operation::PeerInput,
            A8RefusalReason::RequiresConfirmedPeer,
        ),
        (A8Operation::Load, A8RefusalReason::PublicLoad),
        (A8Operation::Rewind, A8RefusalReason::PublicRewind),
        (A8Operation::Predict, A8RefusalReason::Prediction),
        (A8Operation::DebugAttach, A8RefusalReason::DebugAttachment),
        (A8Operation::Mutation, A8RefusalReason::Mutation),
        (
            A8Operation::InformedPresentation,
            A8RefusalReason::InformedPresentation,
        ),
    ] {
        assert_eq!(
            machine.check_operation(operation),
            refusal(IntegrityClaim::Verify, reason)
        );
    }
    assert!(matches!(
        machine.push_events(&[trigger(90)]),
        Err(A8EventError::Refused(_))
    ));
    assert!(machine.reset(ResetKind::PowerOn).is_err());
    assert_eq!(machine.load_bytes(FILE, &before), Err(StateError::Refused));
    assert_eq!(machine.configure_rewind(3), Err(StateError::Refused));
    assert_eq!(machine.rewind(1), Err(StateError::Refused));
    assert!(machine.set_run_ahead(Some(NonZeroU8::MIN)).is_err());
    assert!(machine.inspect(Some(0xd810)).is_err());
    let (outcome, output) = run(&mut machine, None, ExecutionPhase::Speculative);
    assert!(matches!(outcome, RunOutcome::Stopped(_)));
    assert_eq!(output, Output::default());
    assert_eq!(machine.save_bytes(FILE).unwrap(), before);
    machine.inspect(None).unwrap();
    machine.set_crop(A8Crop::FullRaster);
    let (outcome, output) = run(&mut machine, None, ExecutionPhase::Replay);
    assert_eq!(outcome, RunOutcome::FrameDone);
    assert_eq!(output.digests, frame_one.digests);
    assert_eq!(output.pcm, frame_one.pcm);
    assert_ne!(output.pixels.len(), frame_one.pixels.len());
    assert!(!machine.observer_journal().is_empty());
    assert!(machine.movie_finished());
    machine.leave_integrity_claim();
    assert_eq!(
        machine.check_claim(IntegrityClaim::Verify),
        refusal(IntegrityClaim::Verify, A8RefusalReason::RequiresColdBoot)
    );
}

/// A crop moves the picture's left edge, not the spot on the screen.
#[test]
fn the_light_gun_hits_the_same_spot_under_every_crop() {
    for (crop, source, active, beam) in [
        (A8Crop::Active, [336, 240], [0, 0, 336, 240], [168, 240]),
        (A8Crop::Overscan, [376, 240], [0, 0, 376, 240], [188, 240]),
        (
            A8Crop::FullRaster,
            [456, 262],
            [68, 8, 376, 240],
            [188, 240],
        ),
    ] {
        let mut machine = session(VideoStandard::Ntsc);
        machine.set_crop(crop);
        machine
            .push_events(&[attach(151, 1, a8::Controller::LightGun)])
            .unwrap();
        frame(&mut machine);
        let geometry = machine.gun_geometry().unwrap();
        assert_eq!(
            (geometry.source, geometry.active, geometry.beam),
            (source, active, beam),
            "{crop:?}"
        );
        // The centre of every picture is colour clock 128.
        machine
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Gun {
                    port: 1,
                    secondary: false,
                    input: GunInput {
                        x: geometry.beam[0] / 2,
                        y: 120,
                        offscreen: false,
                        buttons: 1,
                    },
                },
            })
            .unwrap();
        frame(&mut machine);
        assert_eq!(pen(&machine), [128 + 43, 130 / 2], "{crop:?}");
    }
}

#[test]
fn cheats_apply_to_guest_ram_and_the_selected_rom_bank_and_replace_atomically() {
    use top_cheats::{Patch, Patches};

    let mut machine = build(config(VideoStandard::Ntsc), STOCK, 0, Some(0x40), true);
    let freeze = Patch::RamByte {
        address: 0x82,
        value: 0xb7,
    };
    let rom = Patch::RomByte {
        address: 0x6000,
        value: 0x5a,
        compare: None,
    };
    machine
        .set_patches(Patches::from_patches([freeze, rom]))
        .unwrap();
    frame(&mut machine);
    assert_eq!(peek(&machine, 0x83), 0x5a, "SALLY loaded the patched bank");
    let frozen = peek(&machine, 0x82);
    let saved = machine.save_bytes(FILE).unwrap();

    let bad = Patch::RomByte {
        address: 0x1_0000,
        value: 0xcc,
        compare: None,
    };
    assert_eq!(
        machine.set_patches(Patches::from_patches([bad])),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(machine.save_bytes(FILE).unwrap(), saved);
    assert_eq!(peek(&machine, 0xa000), 0x5a);

    let mut control = build(config(VideoStandard::Ntsc), STOCK, 0, Some(0x40), true);
    control.load_bytes(FILE, &saved).unwrap();
    assert_eq!(
        peek(&control, 0xa000),
        0x43,
        "a state does not carry the ROM patch"
    );
    machine.load_bytes(FILE, &saved).unwrap();
    assert_eq!(
        peek(&machine, 0xa000),
        0x5a,
        "loading a state keeps the active ROM patch"
    );
    frame(&mut machine);
    frame(&mut control);
    assert_eq!(
        peek(&control, 0x82).wrapping_sub(peek(&machine, 0x82)),
        frozen.wrapping_sub(0xb7),
        "RAM freeze is reapplied at the next field"
    );
    assert_ne!(frozen, 0xb7, "the guest overwrote the first field freeze");

    machine.set_patches(Patches::new()).unwrap();
    assert_eq!(
        peek(&machine, 0xa000),
        0x43,
        "clearing restores the original bank bytes"
    );
    frame(&mut machine);
    assert_eq!(peek(&machine, 0x83), 0x43);
}

#[test]
fn active_cheats_refuse_every_claim_and_verify_refuses_cheat_installation() {
    use top_cheats::{Patch, Patches, Support};

    let boot = config(VideoStandard::Ntsc);
    let clean = || build(boot, STOCK, 0, Some(0x40), true);
    let patches = || {
        Patches::from_patches([Patch::RomByte {
            address: 0,
            value: 0x9b,
            compare: None,
        }])
    };
    let mut recorder = clean();
    recorder.begin_movie().unwrap();
    let expected = frame(&mut recorder);
    let movie = recorder.finish_movie().unwrap().unwrap();

    let mut machine = clean();
    machine.set_patches(patches()).unwrap();
    let before = machine.save_bytes(FILE).unwrap();
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(
            machine.enter_integrity_claim(claim),
            refusal(claim, A8RefusalReason::Cheats)
        );
    }
    assert_eq!(
        machine.start_movie(movie.clone(), true),
        Err(A8MovieError::Refused(A8Refusal {
            claim: Some(IntegrityClaim::Verify),
            reason: A8RefusalReason::Cheats,
        }))
    );
    let unclaimed = Err(A8MovieError::Refused(A8Refusal {
        claim: None,
        reason: A8RefusalReason::Cheats,
    }));
    assert_eq!(machine.begin_movie(), unclaimed);
    assert_eq!(machine.start_movie(movie.clone(), false), unclaimed);
    assert_eq!(machine.save_bytes(FILE).unwrap(), before);
    assert_eq!(peek(&machine, 0xa000), 0x9b);
    assert_eq!(machine.active_integrity_claim(), None);
    machine.set_patches(Patches::new()).unwrap();
    assert_eq!(
        machine.enter_integrity_claim(IntegrityClaim::Verify),
        refusal(IntegrityClaim::Verify, A8RefusalReason::RequiresColdBoot)
    );

    let mut verify = clean();
    verify.start_movie(movie, true).unwrap();
    let before = verify.save_bytes(FILE).unwrap();
    assert_eq!(verify.set_patches(patches()), Err(DebugError::Refused));
    assert_eq!(verify.set_cheats(patches()), Support::NONE);
    assert_eq!(peek(&verify, 0xa000), 0x40);
    assert_eq!(verify.save_bytes(FILE).unwrap(), before);
    assert_eq!(
        verify.active_integrity_claim(),
        Some(IntegrityClaim::Verify)
    );
    assert_eq!(frame(&mut verify), expected);
}

#[test]
fn verify_requires_pinned_host_seed_and_cartridge_and_rejects_a_public_checkpoint() {
    let mut boot = config(VideoStandard::Pal);
    boot.seed = A8Seed::Host(713);
    let clean = || build(boot, STOCK, 0, Some(0x40), true);
    let mut recorder = clean();
    recorder.begin_movie().unwrap();
    let expected = frame(&mut recorder);
    let movie = recorder.finish_movie().unwrap().unwrap();

    let mut different_seed = build(
        A8Boot {
            seed: A8Seed::User(713),
            ..boot
        },
        STOCK,
        0,
        Some(0x40),
        true,
    );
    let mut different_cart = build(boot, STOCK, 0, Some(0x41), true);
    for session in [&mut different_seed, &mut different_cart] {
        let before = session.state_hash().unwrap();
        assert_eq!(
            session.start_movie(movie.clone(), true),
            Err(A8MovieError::Identity)
        );
        assert_eq!(session.state_hash().unwrap(), before);
        assert_eq!(session.active_integrity_claim(), None);
    }

    let mut verify = clean();
    let mut checkpoint = verify.checkpoint().unwrap();
    verify.start_movie(movie.clone(), true).unwrap();
    let before = verify.state_hash().unwrap();
    assert_eq!(
        verify.restore_checkpoint(&mut checkpoint),
        Err(StateError::Refused)
    );
    assert_eq!(verify.state_hash().unwrap(), before);
    assert_eq!(frame(&mut verify), expected);
    assert!(verify.movie_finished());

    let mut restored = clean();
    restored
        .load_bytes(FILE, &clean().save_bytes(FILE).unwrap())
        .unwrap();
    assert_eq!(
        restored.start_movie(movie, true),
        Err(A8MovieError::Refused(A8Refusal {
            claim: Some(IntegrityClaim::Verify),
            reason: A8RefusalReason::RequiresColdBoot,
        }))
    );
}

const SALLY: SourceId = SourceId(0);

/// An OS that calls `$A000` in banks 2 and 3 in turn, through a cartridge whose
/// banks differ only in the byte their routine loads.
fn banked() -> A8Session {
    let code = [
        0x78, 0xa2, 0xff, 0x9a, // SEI; LDX #$FF; TXS.
        0xad, 0x02, 0xd5, 0x20, 0x00, 0xa0, // $D804: bank 2; JSR $A000.
        0xad, 0x03, 0xd5, 0x20, 0x00, 0xa0, // $D80A: bank 3; JSR $A000.
        0x4c, 0x04, 0xd8, // JMP $D804.
    ];
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    let mut payload = vec![0xea; 0x1_0000];
    for (bank, bytes) in payload.chunks_exact_mut(0x2000).enumerate() {
        // LDA #bank; RTS.
        bytes[..3].copy_from_slice(&[0xa9, bank.to_le_bytes()[0], 0x60]);
    }
    let cart = resolve(&payload, Some(Scheme::Williams64.cart_type()), &[]).unwrap();
    A8Session::boot(
        config(VideoStandard::Ntsc),
        RomImages {
            os: Some(os.into()),
            ..RomImages::default()
        },
        A8FirmwareOrigin::Test,
        Some(&cart),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn debug_stop(machine: &mut A8Session) -> StopReason {
    let (outcome, _) = run(machine, None, ExecutionPhase::Retained);
    let RunOutcome::Stopped(reason) = outcome else {
        panic!("wanted a debugger stop");
    };
    reason
}

fn step(machine: &mut A8Session, unit: StepUnit) -> StopReason {
    let id = Probe::step(machine, unit).unwrap();
    let reason = debug_stop(machine);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
    assert!(!reason.step_pending);
    reason
}

fn pc(machine: &A8Session) -> u32 {
    machine.location(SALLY).unwrap().pc
}

#[test]
fn imported_symbols_follow_the_live_rom_bank_and_stay_out_of_state() {
    use top_session::a8::A8Symbols;

    let mut machine = banked();
    let state = machine.save_bytes(FILE).unwrap();
    let debug = b"version\tmajor=2,minor=0\n\
        seg\tid=0,name=\"LOW\",start=0xA000,ooffs=0x4000\n\
        seg\tid=1,name=\"HIGH\",start=0xA000,ooffs=0x6000\n\
        sym\tid=0,name=\"SecondBank\",val=0xA000,seg=0\n\
        sym\tid=1,name=\"ThirdBank\",val=0xA000,seg=1\n";
    let (symbols, diagnostics) = A8Symbols::import(&[
        ("test.dbg", debug),
        ("test.lab", b"Label table:\n00 A000 Unplaced\n"),
    ]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    machine.set_symbols(symbols, diagnostics);
    assert_eq!(machine.save_bytes(FILE).unwrap(), state);
    let listing =
        |machine: &A8Session, address| machine.listing(SALLY, address, 1).unwrap().remove(0);
    assert_eq!(
        listing(&machine, 0xa000).label,
        Some(("Bank 00 · ROM $00000".into(), 0))
    );
    assert_eq!(
        machine.break_at_label("Unplaced"),
        Err(DebugError::InvalidTarget)
    );

    let second = machine.break_at_label("SecondBank").unwrap();
    let third = machine.break_at_label("ThirdBank").unwrap();
    assert_eq!(debug_stop(&mut machine).stops[0].rule_id, second);
    assert_eq!(
        listing(&machine, 0xa000).label,
        Some(("SecondBank".into(), 0))
    );
    assert_eq!(
        listing(&machine, 0xd807).target,
        Some(("SecondBank".into(), 0))
    );
    assert_eq!(debug_stop(&mut machine).stops[0].rule_id, third);
    assert_eq!(
        listing(&machine, 0xa000).label,
        Some(("ThirdBank".into(), 0))
    );
    // A trace row names the bank that it ran in, not the live one.
    assert_eq!(
        machine.symbol_at(SALLY, 0xa000, Some(2)),
        Some(("SecondBank".into(), 0))
    );
    assert_eq!(machine.symbol_at(SALLY, 0xa000, Some(1)), None);
    assert_eq!(machine.symbol_at(SALLY, 0xa000, Some(8)), None);
}

#[test]
fn unqualified_symbols_are_visible_only_in_a_fixed_cartridge_window() {
    use top_session::a8::A8Symbols;

    let mut os = vec![0xea; 0x4000];
    // Disable both XEGS cartridge windows, then stop in the OS.
    os[0x1800..0x1808].copy_from_slice(&[0xa9, 0x80, 0x8d, 0x00, 0xd5, 0x4c, 0x05, 0xd8]);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    let payload = vec![0xea; 0x8000];
    let cart = resolve(&payload, Some(Scheme::SwitchableXegs32.cart_type()), &[]).unwrap();
    let mut machine = A8Session::boot(
        config(VideoStandard::Ntsc),
        RomImages {
            os: Some(os.into()),
            ..RomImages::default()
        },
        A8FirmwareOrigin::Test,
        Some(&cart),
        NonZeroU64::MIN,
    )
    .unwrap();
    let (symbols, diagnostics) =
        A8Symbols::import(&[("game.sym", b"Switchable = $8000\nFixed = $A000\n")]);
    machine.set_symbols(symbols, diagnostics);
    assert_eq!(machine.symbol_at(SALLY, 0x8000, None), None);
    assert_eq!(
        machine.symbol_at(SALLY, 0xa000, None),
        Some(("Fixed".into(), 0))
    );

    let after_disable = machine.break_at_label("OS:D805").unwrap();
    assert_eq!(debug_stop(&mut machine).stops[0].rule_id, after_disable);
    assert_eq!(machine.symbol_at(SALLY, 0xa000, None), None);
}

#[test]
fn the_listing_prefers_a_player_name_to_a_register_name() {
    use top_session::a8::A8Symbols;

    let mut machine = session(VideoStandard::Ntsc);
    let line = |machine: &A8Session| machine.listing(SALLY, 0xd806, 1).unwrap().remove(0);
    assert_eq!(line(&machine).text, "STA $D01A ; COLBK");

    let (symbols, diagnostics) = A8Symbols::import(&[("game.sym", b"Backdrop = $D01A\n")]);
    machine.set_symbols(symbols, diagnostics);
    assert_eq!(line(&machine).text, "STA $D01A ; Backdrop");
}

#[test]
fn a_banked_breakpoint_stops_only_in_its_bank_and_leaves_the_run_unchanged() {
    let mut straight = banked();
    let expected = frame(&mut straight);
    let state = straight.save_bytes(FILE).unwrap();

    let mut machine = banked();
    let id = machine.break_at_label("03:A000").unwrap();
    assert_eq!(
        machine.rules(),
        [(
            id,
            Rule {
                source: SALLY,
                selector: RuleSelector::Conditional {
                    trigger: RuleTrigger::Pc(0xa000),
                    options: RuleOptions {
                        condition: Some("bank == 3".into()),
                        ..RuleOptions::default()
                    },
                },
            }
        )]
    );
    for matches in 1..=20 {
        let reason = debug_stop(&mut machine);
        assert_eq!(reason.stops[0].rule_id, id);
        let location = reason.stops[0].location.as_ref().unwrap();
        assert_eq!(location.bytes, [0xa9, 3]);
        assert_eq!(
            location.label,
            Some(("Bank 03 · ROM $06000".into(), 0)),
            "the location names the mapped storage"
        );
        assert_eq!(machine.evaluate_expression(SALLY, "bank"), Ok(3));
        assert_eq!(machine.rule_status(id).unwrap().matches, matches);
    }
    // The other bank gets there too, and a storage that never maps does not.
    let other = machine.break_at_label("02:A000").unwrap();
    let never = machine.break_at_label("RAM:A000").unwrap();
    let reason = debug_stop(&mut machine);
    assert_eq!(reason.stops[0].rule_id, other);
    assert_eq!(debug_stop(&mut machine).stops[0].rule_id, id);
    assert_eq!(machine.rule_status(never).unwrap().matches, 0);
    assert!(!machine.rule_status(never).unwrap().disabled);
    for id in [id, other, never] {
        machine.clear_rule(id).unwrap();
    }
    assert!(!machine.armed());
    assert_eq!(machine.clear_rule(id), Err(DebugError::UnknownRule));
    assert_eq!(frame(&mut machine), expected);
    assert_eq!(machine.save_bytes(FILE).unwrap(), state);
}

#[test]
fn steps_follow_calls_and_the_beam_and_leave_the_run_unchanged() {
    let mut straight = banked();
    let expected = frame(&mut straight);

    let mut machine = banked();
    let entry = machine.break_at_label("OS:D807").unwrap();
    debug_stop(&mut machine);
    machine.clear_rule(entry).unwrap();
    assert_eq!(pc(&machine), 0xd807);
    let rows = machine.listing(SALLY, 0xd804, 2).unwrap();
    assert_eq!((rows[0].pc, rows[1].pc), (0xd804, 0xd807));
    assert_eq!(rows[1].bytes, [0x20, 0x00, 0xa0]);
    assert_eq!(rows[0].label, Some(("OS · ROM $1804".into(), 0)));

    step(&mut machine, StepUnit::Instruction { master: SALLY });
    assert_eq!(pc(&machine), 0xa000);
    step(&mut machine, StepUnit::Out { master: SALLY });
    assert_eq!(pc(&machine), 0xd80a);
    step(
        &mut machine,
        StepUnit::RunTo {
            master: SALLY,
            pc: 0xd80d,
        },
    );
    step(&mut machine, StepUnit::Over { master: SALLY });
    assert_eq!(pc(&machine), 0xd810);
    let registers = machine.registers(SALLY).unwrap();
    assert_eq!((registers[1].name, registers[1].value), ("A", 3));

    step(&mut machine, StepUnit::Line);
    let beam = machine.beam().unwrap();
    assert_eq!(beam.clock, 0);
    let target = beam.line + 2;
    step(
        &mut machine,
        StepUnit::Beam(BeamTarget::Position {
            line: target,
            clock: 7,
        }),
    );
    let beam = machine.beam().unwrap();
    assert_eq!((beam.line, beam.clock), (target, 7));
    assert_eq!(
        machine.step(StepUnit::Beam(BeamTarget::Position {
            line: 262,
            clock: 0
        })),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(frame(&mut machine), expected);
    assert_eq!(
        machine.save_bytes(FILE).unwrap(),
        straight.save_bytes(FILE).unwrap()
    );

    let end = step(&mut machine, StepUnit::Field);
    assert!(end.field_finalized);
    assert_eq!(machine.beam().unwrap().line, 248);
}

#[test]
fn the_probe_is_closed_to_what_the_board_does_not_offer() {
    let mut machine = banked();
    assert!(machine.probe().is_some());
    let event = Rule {
        source: SALLY,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Event {
                kind: 0x5203,
                claim: None,
            },
            options: RuleOptions::default(),
        },
    };
    assert_eq!(machine.set_rule(event), Err(DebugError::Unsupported));
    assert_eq!(
        machine.break_at_label("PIA:D300"),
        Err(DebugError::InvalidTarget)
    );
    let mut bytes = [0; 2];
    Probe::peek(&machine, AddressSpace(0), 0xa000, &mut bytes).unwrap();
    assert_eq!(bytes, [0xa9, 0]);
    assert_eq!(
        Probe::peek(&machine, AddressSpace(0), 0xffff, &mut bytes),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        machine.evaluate_expression(SALLY, "pia.PORTB == $D301 && gtia.COLBK == $D01A"),
        Ok(1)
    );
    machine.set_run_ahead(Some(NonZeroU8::MIN)).unwrap();
    assert!(machine.probe().is_none());
}

/// Selects the self-test ROM through the PIA and writes DRAM once.
fn self_test() -> A8Session {
    let code = [
        0x78, // SEI.
        0xa9, 0x04, 0x8d, 0x03, 0xd3, // PBCTL: select the output latch.
        0xa9, 0x7f, 0x8d, 0x01, 0xd3, // PORTB latch.
        0xa9, 0x00, 0x8d, 0x03, 0xd3, // PBCTL: select the direction register.
        0xa9, 0xff, 0x8d, 0x01, 0xd3, // $D812: all outputs.
        0xa9, 0x04, 0x8d, 0x03, 0xd3, // PBCTL.
        0x8d, 0x00, 0x06, // $D81A: STA $0600.
        0x4c, 0x1d, 0xd8, // JMP $D81D.
    ];
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    A8Session::boot(
        config(VideoStandard::Ntsc),
        RomImages {
            os: Some(os.into()),
            ..RomImages::default()
        },
        A8FirmwareOrigin::Test,
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn the_map_and_the_last_writers_are_inspected_without_a_side_effect() {
    const DRAM: AddressSpace = AddressSpace(1);
    let mut straight = self_test();
    let expected = frame(&mut straight);
    let state = straight.save_bytes(FILE).unwrap();

    let mut machine = self_test();
    assert!(
        machine
            .a8_ext()
            .unwrap()
            .a8_system()
            .unwrap()
            .portb_writer
            .is_none()
    );
    assert_eq!(
        machine.last_writer(DRAM, 0x600),
        Err(DebugError::Unavailable)
    );
    machine.set_last_writer_tracking(true).unwrap();
    assert!(!machine.armed());
    assert_eq!(frame(&mut machine), expected);

    let origin = |writer: LastWriter| match writer {
        LastWriter::Covered { write, .. } => Some((write.origin, write.value)),
        LastWriter::UnknownBeforeCoverage { .. } => None,
    };
    let view = machine.a8_ext().unwrap().a8_system().unwrap();
    assert_eq!((view.pia[1].output, view.pia[1].direction), (0x7f, 0xff));
    assert_eq!(view.pia[1].control & 0x3f, 4);
    assert_eq!(view.mapping & 0xc3, 0x43);
    assert_eq!(
        origin(view.portb_writer.unwrap()),
        Some((WriterOrigin::Instruction { pc: 0xd812 }, 0xff))
    );
    let ranges: Vec<_> = view
        .ranges
        .iter()
        .map(|range| (range.first, range.last, range.storage))
        .collect();
    assert_eq!(
        ranges,
        [
            (0x0000, 0x4fff, A8Storage::Ram),
            (0x5000, 0x57ff, A8Storage::SelfTest),
            (0x5800, 0xbfff, A8Storage::Ram),
            (0xc000, 0xcfff, A8Storage::Os),
            (0xd000, 0xd0ff, A8Storage::Gtia),
            (0xd100, 0xd1ff, A8Storage::Expansion),
            (0xd200, 0xd2ff, A8Storage::Pokey),
            (0xd300, 0xd3ff, A8Storage::Pia),
            (0xd400, 0xd4ff, A8Storage::Antic),
            (0xd500, 0xd5ff, A8Storage::CartridgeControl),
            (0xd600, 0xd7ff, A8Storage::Expansion),
            (0xd800, 0xffff, A8Storage::Os),
        ]
    );
    assert_eq!(
        origin(machine.last_writer(DRAM, 0x600).unwrap()),
        Some((WriterOrigin::Instruction { pc: 0xd81a }, 4))
    );
    assert_eq!(origin(machine.last_writer(DRAM, 0x601).unwrap()), None);
    assert_eq!(
        machine.last_writer_storage(AddressSpace(0), 0x600),
        Some((DRAM, 0x600))
    );
    // The self-test ROM covers this DRAM.
    assert_eq!(machine.last_writer_storage(AddressSpace(0), 0x5000), None);
    let mut byte = [0];
    Probe::peek(&machine, DRAM, 0x600, &mut byte).unwrap();
    assert_eq!(byte, [4]);
    assert_eq!(machine.save_bytes(FILE).unwrap(), state);

    // A load starts the coverage again.
    machine.load_bytes(FILE, &state).unwrap();
    assert_eq!(machine.last_writer_tracking(), Some(true));
    assert_eq!(origin(machine.last_writer(DRAM, 0x600).unwrap()), None);
}

#[test]
fn edits_reach_dram_undo_and_never_pass_through_a_rom() {
    const BUS: AddressSpace = AddressSpace(0);
    const DRAM: AddressSpace = AddressSpace(1);
    let mut straight = self_test();
    frame(&mut straight);
    let mut machine = self_test();
    frame(&mut machine);
    let state = machine.save_bytes(FILE).unwrap();
    let read = |machine: &A8Session, address| {
        let mut byte = [0];
        Probe::peek(machine, DRAM, address, &mut byte).unwrap();
        byte[0]
    };

    // The self-test ROM covers the DRAM at $5000. Only the physical view edits it.
    assert_eq!(
        machine.edit_memory(BUS, 0x5000, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        machine.edit_memory(BUS, 0x4fff, &[1, 2]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        machine.edit_memory(DRAM, 0xffff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(machine.save_bytes(FILE).unwrap(), state);

    let covered = read(&machine, 0x5000);
    machine.edit_memory(DRAM, 0x5000, &[!covered]).unwrap();
    assert_eq!(read(&machine, 0x5000), !covered);
    machine.undo_mutation().unwrap();
    assert_eq!(read(&machine, 0x5000), covered);
    machine.redo_mutation().unwrap();
    assert_eq!(read(&machine, 0x5000), !covered);
    machine.undo_mutation().unwrap();
    assert_eq!(machine.save_bytes(FILE).unwrap(), state);
    assert_eq!(frame(&mut machine), frame(&mut straight));
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    const DRAM: AddressSpace = AddressSpace(1);
    let mut session = self_test();
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: DRAM,
        address: 0x700,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session.memory_search_start(request).unwrap();
    assert!(session.memory_search_page(0, 1).is_ok());
    assert!(!session.armed());

    let id = session.add_freeze(DRAM, 0x700, 1).unwrap();
    assert!(session.armed());
    frame(&mut session);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn a_freeze_holds_its_byte_until_it_is_removed_or_a_state_loads() {
    const DRAM: AddressSpace = AddressSpace(1);
    let mut machine = self_test();
    let state = machine.save_bytes(FILE).unwrap();
    let id = machine.add_freeze(DRAM, 0x700, 1).unwrap();
    assert_eq!(machine.freezes()[0].id, id);
    let held = machine.freezes()[0].bytes[0];
    machine.edit_memory(DRAM, 0x700, &[!held]).unwrap();
    frame(&mut machine);
    let mut byte = [0];
    Probe::peek(&machine, DRAM, 0x700, &mut byte).unwrap();
    assert_eq!(byte, [held]);
    // A prediction would write the byte on a cut it throws away.
    assert!(machine.set_run_ahead(Some(NonZeroU8::MIN)).is_err());
    machine.load_bytes(FILE, &state).unwrap();
    assert!(machine.freezes().is_empty());
}

#[test]
fn chip_views_follow_the_standard_and_leave_the_run_unchanged() {
    for (video, clock_hz, lines) in [
        (VideoStandard::Ntsc, 1_789_772, 262),
        (VideoStandard::Pal, 1_773_447, 312),
    ] {
        let mut straight = session(video);
        let expected = frame(&mut straight);
        let mut machine = session(video);
        machine
            .set_gtia_render(GtiaRenderOptions {
                enabled: true,
                raw: true,
                ..GtiaRenderOptions::OFF
            })
            .unwrap();
        assert!(!machine.armed());
        assert_eq!(frame(&mut machine), expected);

        // The guest set COLBK to $36 and AUDC1 to $1F.
        let gtia = machine.gtia_view().unwrap();
        assert_eq!(gtia.colours[8].value, 0x36);
        assert_eq!(gtia.colours[8].rgb, a8_pal_colour(0x36));
        let pokey = machine.pokey_view().unwrap();
        assert_eq!(pokey.clock_hz, clock_hz);
        assert_eq!(pokey.channels[0].audc, 0x1f);
        assert!(pokey.channels[0].volume_only);
        let render = machine.gtia_render_frame().unwrap();
        assert_eq!((render.width, render.height), (228, lines));
        assert!(render.pixels.iter().any(|&pixel| pixel != 0));

        machine.set_gtia_render(GtiaRenderOptions::OFF).unwrap();
        assert_eq!(machine.gtia_render_frame(), Err(DebugError::Unavailable));
    }
}

#[test]
fn the_dma_map_covers_a_field_of_each_standard_and_leaves_the_run_unchanged() {
    for (video, lines) in [(VideoStandard::Ntsc, 262), (VideoStandard::Pal, 312)] {
        let mut straight = session(video);
        let expected = frame(&mut straight);
        let mut machine = session(video);
        machine.set_a5200_video_tracking(true).unwrap();
        assert!(!machine.armed());
        assert_eq!(frame(&mut machine), expected);

        let view = machine.a5200_dma().unwrap();
        assert_eq!((view.lines.len(), view.slots.len()), (lines, lines * 114));
        assert_eq!(view.lines[100].observed, 114);
        let owners = &view.slots[100 * 114..101 * 114];
        for owner in [A5200SlotOwner::Cpu, A5200SlotOwner::Refresh] {
            assert!(owners.iter().any(|slot| slot.owner == Some(owner)));
        }
        // The guest writes COLBK once.
        assert!(view.events.iter().any(|event| matches!(
            event.detail,
            A5200EventDetail::Write {
                address: 0xd01a,
                value: 0x36,
                register: Some(_),
            }
        )));
        // It leaves ANTIC's DMA off, so no display list was fetched.
        let list = machine.a5200_display_list().unwrap();
        assert_eq!(list.frame, view.frame);
        assert!(list.instructions.is_empty());

        machine.set_a5200_video_tracking(false).unwrap();
        assert_eq!(machine.a5200_dma().unwrap().frame, None);
    }
}

#[test]
fn mute_and_solo_change_host_playback_only() {
    const MUTE: PokeyMix = PokeyMix {
        muted: [true; 4],
        solo: [false; 4],
    };
    const SOLO: PokeyMix = PokeyMix {
        muted: [true; 4],
        solo: [true, false, false, false],
    };
    for video in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let mut straight = session(video);
        let mut muted = session(video);
        let mut solo = session(video);
        muted.set_pokey_mix(MUTE).unwrap();
        solo.set_pokey_mix(SOLO).unwrap();
        assert_eq!(muted.pokey_view().unwrap().mix, MUTE);
        for _ in 0..3 {
            let expected = frame(&mut straight);
            let seen = frame(&mut muted);
            assert_eq!(seen.digests, expected.digests);
            assert_eq!(seen.pixels, expected.pixels);
            assert_eq!(
                (seen.first, seen.pcm.len()),
                (expected.first, expected.pcm.len())
            );
            // The guest drives channel 1 only, so its solo is the whole mix.
            assert_ne!(seen.pcm, expected.pcm);
            assert_eq!(frame(&mut solo), expected);
        }
        assert_eq!(
            muted.save_bytes(FILE).unwrap(),
            straight.save_bytes(FILE).unwrap()
        );

        muted.set_pokey_mix(PokeyMix::default()).unwrap();
        assert_eq!(frame(&mut muted), frame(&mut straight));
    }
}

#[test]
fn rom_views_show_the_whole_rom_and_refuse_edits() {
    const OS: AddressSpace = AddressSpace(3);
    const CARTRIDGE: AddressSpace = AddressSpace(6);
    let mut machine = session(VideoStandard::Ntsc);
    let names: Vec<_> = Probe::address_spaces(&machine)
        .iter()
        .map(|&(_, name)| name)
        .collect();
    assert_eq!(
        names,
        [
            "CPU bus",
            "DRAM",
            "PIA write shadow",
            "OS ROM",
            "Cartridge ROM"
        ]
    );
    assert_eq!(Probe::memory_len(&machine, OS), Some(0x4000));
    assert_eq!(Probe::memory_len(&machine, CARTRIDGE), Some(0x1_0000));
    // The BASIC socket is empty.
    assert_eq!(Probe::memory_len(&machine, AddressSpace(4)), None);

    let mut byte = [0];
    for bank in 0..8_u8 {
        let offset = u64::from(bank) * 0x2000;
        Probe::peek(&machine, CARTRIDGE, offset, &mut byte).unwrap();
        assert_eq!(byte, [0x40 + bank]);
    }
    // The first instruction of the synthetic OS, SEI.
    Probe::peek(&machine, OS, 0x1800, &mut byte).unwrap();
    assert_eq!(byte, [0x78]);
    assert_eq!(
        Probe::peek(&machine, OS, 0x4000, &mut byte),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        machine.edit_memory(CARTRIDGE, 0, &[0]),
        Err(DebugError::Refused)
    );
}

#[test]
fn cdl_and_trace_follow_physical_banks_across_a_stop_without_changing_the_run() {
    use top_host_api::{CdlConfig, CdlFlags, TraceConfig};

    // The memory catalog is the source of the physical cartridge space.
    let mut machine = banked();
    let rom = machine
        .address_spaces()
        .iter()
        .find(|(_, name)| *name == "Cartridge ROM")
        .unwrap()
        .0;
    let mut plain = banked();
    let expected = frame(&mut plain);
    let expected_state = plain.save_bytes(FILE).unwrap();

    assert!(machine.trace_config().is_none());
    assert!(machine.cdl_summary().unwrap().spaces.is_empty());
    assert_eq!(machine.cdl_export_source(), Err(DebugError::Unavailable));

    let cpus = machine.trace_cpus();
    machine.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    machine
        .set_trace_logging(Some(TraceConfig {
            capacity: 64,
            cpus,
            capture_registers: true,
        }))
        .unwrap();
    let id = machine.break_at_label("03:A000").unwrap();
    assert_eq!(debug_stop(&mut machine).stops[0].rule_id, id);

    let bank2 = 2 * 0x2000;
    let bank3 = 3 * 0x2000;
    assert_eq!(
        machine.cdl_read(rom, bank2, 3).unwrap(),
        [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::CODE]
    );
    assert_eq!(
        machine.cdl_read(rom, bank3, 3).unwrap(),
        [CdlFlags::NONE; 3]
    );
    let trace = machine.trace_log().unwrap();
    let row = trace.entries.iter().find(|row| row.pc == 0xa000).unwrap();
    assert_eq!(row.bank, Some(2));
    assert_eq!(row.instruction_bytes(), [0xa9, 2]);
    assert!(row.registers.is_some());

    let source = machine.cdl_export_source().unwrap();
    let mut sections = source.split("\n; Payload ").skip(1);
    let unexplored = sections.next().unwrap();
    assert!(unexplored.starts_with("$000000, bank $00, CPU $A000"));
    assert!(unexplored.contains(".byte $A9, $00, $60"));
    let executed = sections.nth(1).unwrap();
    assert!(executed.starts_with("$004000, bank $02, CPU $A000"));
    assert!(executed.contains("LDA #$02"));
    let pending = sections.next().unwrap();
    assert!(pending.starts_with("$006000, bank $03, CPU $A000"));
    assert!(pending.contains(".byte $A9, $03, $60"));

    machine.clear_rule(id).unwrap();
    assert_eq!(frame(&mut machine), expected);
    assert_eq!(machine.save_bytes(FILE).unwrap(), expected_state);
    assert_eq!(
        machine.cdl_read(rom, bank3, 3).unwrap(),
        [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::CODE]
    );
    assert!(
        machine
            .a5200_cdl_export_mads()
            .unwrap()
            .contains("LDA #$03")
    );

    machine.set_trace_logging(None).unwrap();
    machine.clear_cdl().unwrap();
    assert_eq!(
        machine.cdl_read(rom, bank2, 3).unwrap(),
        [CdlFlags::NONE; 3]
    );
    machine.set_cdl_logging(None).unwrap();
    assert!(machine.trace_log().unwrap().entries.is_empty());
    assert!(machine.cdl_summary().unwrap().spaces.is_empty());
    assert_eq!(frame(&mut machine), frame(&mut plain));
    assert_eq!(
        machine.save_bytes(FILE).unwrap(),
        plain.save_bytes(FILE).unwrap()
    );
    // An attached observer would refuse prediction even with no stopping rule.
    machine.set_run_ahead(Some(NonZeroU8::MIN)).unwrap();
}

fn fault_fixture(guest: &[u8], with_cart: bool) -> A8Session {
    #[rustfmt::skip]
    let firmware = [
        0x78, // SEI.
        0xa9, 0x5a, 0x8d, 0x20, 0xc1, // Probe shadowed RAM from OS ROM.
        0xa9, 0x36, 0x8d, 0x1a, 0xd0, // Set the background.
        0xa9, 0x03, 0x8d, 0x0f, 0xd2, // Enable POKEY clocks.
        0xa9, 0x1f, 0x8d, 0x01, 0xd2, // Enable volume-only sound.
        0xa9, 0x04, 0x8d, 0x03, 0xd3, // Select the PORTB output latch.
        0xa9, 0xff, 0x8d, 0x01, 0xd3, // Set the latch before changing direction.
        0xa9, 0x00, 0x8d, 0x03, 0xd3, // Select the direction register.
        0xa9, 0xff, 0x8d, 0x01, 0xd3, // Drive PORTB pins high.
        0xa9, 0x04, 0x8d, 0x03, 0xd3, // Select the output latch again.
        0xa2, 0x00, // LDX #0.
        0xbd, 0x00, 0xd9, 0x9d, 0x00, 0x06, 0xe8, // Copy guest code to $0600.
        0xe0, u8::try_from(guest.len()).unwrap(), 0xd0, 0xf5, // CPX #len; BNE copy.
        0x4c, 0x00, 0x06, // JMP $0600.
    ];
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + firmware.len()].copy_from_slice(&firmware);
    os[0x1900..0x1900 + guest.len()].copy_from_slice(guest);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    let payload: Vec<_> = (0..0x1_0000_usize)
        .map(|offset| u8::try_from(offset / 0x2000).unwrap())
        .collect();
    let cart =
        with_cart.then(|| resolve(&payload, Some(Scheme::Williams64.cart_type()), &[]).unwrap());
    A8Session::boot(
        config(VideoStandard::Ntsc),
        RomImages {
            os: Some(os.into()),
            basic: Some(vec![0xea; 0x2000].into()),
            game: Some(vec![0xea; 0x2000].into()),
        },
        A8FirmwareOrigin::Test,
        cart.as_ref(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn guest_faults_count_each_strobe_without_changing_state_picture_or_sound() {
    #[rustfmt::skip]
    let guest = [
        0xa9, 0x5a, 0x8d, 0x23, 0xc1, // Write into OS ROM from RAM.
        0x8d, 0x00, 0xd5, // Write to CCTL with an empty slot.
        0xee, 0xff, 0xd5, // INC CCTL: one dummy write and one final write.
        0x8d, 0x00, 0x80, 0x8d, 0x00, 0xa0, // Unclaimed cartridge windows are RAM.
        0xa9, 0x7d, 0x8d, 0x01, 0xd3, // Select self-test and BASIC.
        0x8d, 0x00, 0x50, 0x8d, 0x00, 0xa0, // Writes to self-test and BASIC ROM.
        0xa9, 0xbf, 0x8d, 0x01, 0xd3, // Select the built-in game.
        0x8d, 0x00, 0xa0, // Write to game ROM.
        0xa9, 0xfe, 0x8d, 0x01, 0xd3, // Disable the firmware overlays.
        0x8d, 0x23, 0xc1, // Now the write reaches RAM.
        0x02, // JAM.
    ];
    let mut play = fault_fixture(&guest, false);
    assert!(!play.a8_ext().unwrap().a8_faults_tracking());
    assert_eq!(
        play.a8_ext().unwrap().a8_faults_view(),
        Err(DebugError::Unavailable)
    );
    let picture_and_sound = frame(&mut play);
    let state = play.save_bytes(FILE).unwrap();

    let mut observed = fault_fixture(&guest, false);
    observed.a8_ext_mut().unwrap().set_a8_faults(true).unwrap();
    assert!(!observed.armed());
    assert_eq!(frame(&mut observed), picture_and_sound);
    assert_eq!(observed.save_bytes(FILE).unwrap(), state);
    assert_eq!(peek(&observed, 0xc123), 0xfe);
    assert_eq!(peek(&observed, 0x8000), 0x5a);
    assert_eq!(peek(&observed, 0xa000), 0x5a);

    let view = observed.a8_ext().unwrap().a8_faults_view().unwrap();
    let findings: Vec<_> = view
        .found
        .iter()
        .map(|f| (f.kind, f.address, f.value, f.pc, f.count))
        .collect();
    let jam = 0x0600 + u16::try_from(guest.len() - 1).unwrap();
    assert_eq!(
        findings,
        [
            (A8FaultKind::FirmwareRomWrite, 0xc123, 0x5a, Some(0x0602), 4),
            (
                A8FaultKind::EmptyCartridgeWrite,
                0xd500,
                0x5a,
                Some(0x0605),
                3
            ),
            (A8FaultKind::Jam, jam, 0x02, Some(jam), 1),
        ]
    );
    assert!(view.found[0].first.edge < view.found[0].last.edge);
    assert!(view.found[1].first.edge < view.found[1].last.edge);
    assert_eq!(view.found[2].first, view.found[2].last);

    observed.load_bytes(FILE, &state).unwrap();
    let faults = observed.a8_ext_mut().unwrap();
    assert!(faults.a8_faults_tracking());
    assert!(faults.a8_faults_view().unwrap().found.is_empty());
    faults.set_a8_faults(false).unwrap();
    assert_eq!(faults.a8_faults_view(), Err(DebugError::Unavailable));
}

#[test]
fn discarded_xegs_debugger_passes_do_not_publish_guest_faults() {
    let guest = [
        0xa9, 0x5a, // LDA #$5A.
        0x8d, 0x00, 0xd5, // Write twice to the empty slot.
        0x8d, 0x01, 0xd5, 0x02, // Then JAM at $0608.
    ];
    let mut straight = fault_fixture(&guest, false);
    straight.a8_ext_mut().unwrap().set_a8_faults(true).unwrap();
    let output = frame(&mut straight);
    let expected = straight.a8_ext().unwrap().a8_faults_view().unwrap();
    let [writes, jam] = expected.found.as_slice() else {
        panic!("expected empty-slot writes and JAM");
    };
    assert_eq!(
        (writes.kind, writes.count),
        (A8FaultKind::EmptyCartridgeWrite, 2)
    );
    assert_eq!((jam.kind, jam.count), (A8FaultKind::Jam, 1));

    let mut observed = fault_fixture(&guest, false);
    observed.a8_ext_mut().unwrap().set_a8_faults(true).unwrap();
    observed.inspect(Some(0x0608)).unwrap();
    // At an exclusive cut the debugger probes the next tick to find tied
    // stops. Its disposable pass sees the second write before we retain it.
    let (result, _) = run(
        &mut observed,
        Some(writes.last.edge),
        ExecutionPhase::Retained,
    );
    assert!(matches!(result, RunOutcome::Stopped(reason) if reason.cut == writes.last));
    let prefix = observed.a8_ext().unwrap().a8_faults_view().unwrap();
    assert_eq!(prefix.found.len(), 1);
    assert_eq!(prefix.found[0].count, 1);
    assert_eq!(prefix.found[0].last, writes.first);

    stop_at_pc(&mut observed, 0x0608);
    let stopped = observed.a8_ext().unwrap().a8_faults_view().unwrap();
    assert_eq!(stopped.found, [*writes]);
    assert_eq!(frame(&mut observed), output);
    assert_eq!(
        observed.a8_ext().unwrap().a8_faults_view().unwrap(),
        expected
    );
    assert_eq!(
        observed.save_bytes(FILE).unwrap(),
        straight.save_bytes(FILE).unwrap()
    );
}

#[test]
fn guest_faults_allow_bank_selection_with_a_cartridge_fitted() {
    #[rustfmt::skip]
    let guest = [
        0xa9, 0x5a, 0x8d, 0x03, 0xd5, // Williams CCTL write selects bank 3.
        0xad, 0x00, 0xa0, 0x85, 0x80, // Copy the mapped byte to RAM.
        0x8d, 0x01, 0xd3, // PORTB is a valid target.
        0x8d, 0x00, 0xa0, // A mounted window can handle strobes itself.
        0x4c, 0x10, 0x06, // Loop at the jump.
    ];
    let mut machine = fault_fixture(&guest, true);
    machine.a8_ext_mut().unwrap().set_a8_faults(true).unwrap();
    frame(&mut machine);
    assert_eq!(peek(&machine, 0x0080), 3);
    assert!(
        machine
            .a8_ext()
            .unwrap()
            .a8_faults_view()
            .unwrap()
            .found
            .is_empty()
    );
}
