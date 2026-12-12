// SPDX-License-Identifier: MPL-2.0
#![cfg(any(unix, windows))]

use std::{
    env,
    num::NonZeroU64,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, EventError, ExecutionPhase, FrameOutputs,
    HostEvent, HostEventKind, PcmBatch, PixelFormat, Ratio, ResetKind, RunControl, RunOutcome,
    StateContext, StateError, StateSink, StateSource, StateToken, Time, VideoOut,
};
use top_libretro_abi::{Phase, RETRO_ENVIRONMENT_SET_GEOMETRY};
use top_libretro_host::{
    AudioMode, AudioStats, Content, Diagnostic, DigestRecorder, HostConfig, InputScript,
    LibretroSession, LoadError, VideoDigest,
};

const PLAY: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn test_lock() -> MutexGuard<'static, ()> {
    static IMAGES: Mutex<()> = Mutex::new(());
    IMAGES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn load(image: &str, content: Content, config: HostConfig) -> Result<LibretroSession, LoadError> {
    let path = PathBuf::from(env::var_os(image).expect("run tools/libretro-fixtures.py"));
    // SAFETY: the gate passes only the in-tree C fixture compiled against
    // the verified header and uses it synchronously on this thread.
    unsafe { LibretroSession::load(&path, content, config) }
}

fn open(audio: AudioMode, decline_environment: bool) -> LibretroSession {
    let content = if decline_environment {
        Content::Data {
            path: None,
            bytes: vec![1],
        }
    } else {
        Content::NoGame
    };
    load(
        "TOP_F5_CORE",
        content,
        HostConfig {
            decline_environment,
            audio,
            ..HostConfig::default()
        },
    )
    .unwrap()
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {
        panic!("fixture has no effects");
    }
}

#[derive(Default)]
struct Audio {
    digests: DigestRecorder,
    first: Vec<u64>,
    rates: Vec<Ratio>,
    samples: Vec<[i16; 2]>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.digests.push(batch);
        self.first.push(batch.first);
        self.rates.push(batch.rate);
        self.samples.extend_from_slice(batch.frames);
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Picture {
    None,
    Duplicate,
    Pixels {
        width: u32,
        height: u32,
        pitch: u32,
        format: PixelFormat,
        bytes: Vec<u8>,
    },
}

struct Observation {
    picture: Picture,
    video_digest: VideoDigest,
    audio: Audio,
    stats: AudioStats,
}

fn run(session: &mut LibretroSession, control: RunControl) -> Observation {
    let mut audio = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::Duplicate,
        audio: &mut audio,
        effects: &mut NoEffects,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    let mut digests = DigestRecorder::default();
    digests.record_video(&out.video);
    let picture = match out.video {
        VideoOut::None => Picture::None,
        VideoOut::Duplicate => Picture::Duplicate,
        VideoOut::Software(frame) => {
            assert!(frame.field.is_none());
            if frame.width == 12 {
                assert_eq!(
                    (frame.aspect.numerator, frame.aspect.denominator.get()),
                    (5, 2)
                );
            }
            Picture::Pixels {
                width: frame.width,
                height: frame.height,
                pitch: frame.pitch,
                format: frame.format,
                bytes: frame.pixels.to_vec(),
            }
        }
        VideoOut::Hardware(_) => panic!("software fixture emitted a hardware frame"),
    };
    Observation {
        picture,
        video_digest: digests.video[0],
        audio,
        stats: session.audio_stats(),
    }
}

#[derive(Default)]
struct Saved(Vec<u8>);

impl StateSink for Saved {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn field(session: &mut LibretroSession) -> u64 {
    let mut raw = [0; 32];
    session
        .serialize_into(StateContext::File, &mut raw)
        .unwrap();
    u64::from_be_bytes(raw[..8].try_into().unwrap())
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn lifecycle_pitch_duplicate_and_geometry() {
    let _test = test_lock();
    assert!(matches!(
        load(
            "TOP_F5_CORE",
            Content::Data {
                path: None,
                bytes: vec![0]
            },
            HostConfig::default()
        ),
        Err(LoadError::ContentRefused)
    ));
    let mut session = open(AudioMode::Batch, false);
    assert_eq!(session.info().name, "F5 test pattern");
    assert_eq!(session.info().content_types, ["pattern"]);
    let register_only = [Diagnostic::Environment {
        command: RETRO_ENVIRONMENT_SET_GEOMETRY,
        phase: Phase::Register,
    }];
    assert_eq!(session.diagnostics().as_ref(), &register_only);

    let first = run(&mut session, PLAY);
    let Picture::Pixels {
        width,
        height,
        pitch,
        format,
        bytes,
    } = first.picture
    else {
        panic!("expected software pixels");
    };
    assert_eq!(
        (width, height, pitch, format),
        (16, 8, 72, PixelFormat::Xrgb8888)
    );
    assert_eq!(bytes.len(), 8 * 72);
    for (y, row) in bytes.chunks_exact(72).enumerate() {
        let colors = if y < 4 {
            [0x00e2_a44b_u32, 0x0028_476e]
        } else {
            [0x0028_476e, 0x00e2_a44b]
        };
        for (x, pixel) in row[..64].chunks_exact(4).enumerate() {
            assert_eq!(pixel, colors[x / 8].to_ne_bytes());
        }
        assert_eq!(&row[64..], &[0; 8]);
    }
    assert_eq!(run(&mut session, PLAY).picture, Picture::Duplicate);
    let third = run(&mut session, PLAY);
    assert!(matches!(
        third.picture,
        Picture::Pixels {
            width: 12,
            height: 6,
            pitch: 56,
            ..
        }
    ));
    let av = session.av_info();
    assert_eq!(
        (av.width, av.height, av.max_width, av.max_height),
        (12, 6, 16, 8)
    );
    assert_eq!((av.aspect.numerator, av.aspect.denominator.get()), (5, 2));
    // The duplicate arrived after GET_CAN_DUPE said yes, and every frame
    // was valid: the runs added no diagnostic.
    assert_eq!(session.diagnostics().as_ref(), &register_only);

    // libretro has one reset entry, served as the soft reset (§8.1, Q20).
    assert_eq!(field(&mut session), 3);
    assert_eq!(
        session.reset(ResetKind::PowerOn),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::PowerOn),
        }),
        Err(EventError::Unsupported)
    );
    assert_eq!(field(&mut session), 3);
    assert_eq!(session.reset(ResetKind::Soft), Ok(()));
    assert_eq!(field(&mut session), 0);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn decline_everything_and_prefilled_states() {
    let _test = test_lock();
    for decline in [false, true] {
        let mut session = open(AudioMode::Batch, decline);
        let first = run(&mut session, PLAY);
        if decline {
            assert!(matches!(
                first.picture,
                Picture::Pixels {
                    format: PixelFormat::Rgb1555,
                    pitch: 40,
                    ..
                }
            ));
        }
        for (context, code) in [
            (StateContext::File, 0),
            (StateContext::SameInstance, 1),
            (StateContext::SameBinary, 2),
            (StateContext::Netplay, 3),
        ] {
            // The core writes a 12-byte prefix. The rest of a pre-filled
            // buffer must reach the caller as it was, at the caller's length.
            let mut raw = [0xa5; 40];
            session.serialize_into(context, &mut raw).unwrap();
            let mut expected = [0xa5; 40];
            expected[..12].fill(0);
            expected[7] = 1;
            expected[8] = if decline { 0 } else { code };
            expected[10] = u8::from(!decline);
            expected[11] = 40;
            assert_eq!(raw, expected);
            let mut sink = Saved::default();
            assert_eq!(
                session.save_state(context, &mut sink),
                Ok(StateToken::Unmanaged)
            );
            let mut owned = [0; 32];
            owned[..12].copy_from_slice(&expected[..12]);
            owned[11] = 32;
            assert_eq!(sink.0, owned);
        }
        let hidden = run(
            &mut session,
            RunControl {
                video: false,
                audio: false,
                ..PLAY
            },
        );
        assert_eq!(hidden.picture, Picture::None);
        assert!(hidden.audio.samples.is_empty());
        assert_eq!(hidden.stats.calls, usize::from(decline));
        let next = run(&mut session, PLAY);
        assert!(matches!(next.picture, Picture::Pixels { .. }));
        assert_eq!(next.audio.first, [800]);
    }
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn audio_back_pressure_and_single_sample() {
    let _test = test_lock();
    let full = run(&mut open(AudioMode::Batch, false), PLAY);
    assert_eq!(
        full.audio.rates,
        [Ratio {
            numerator: 48_000,
            denominator: NonZeroU64::MIN,
        }]
    );
    assert_eq!(full.audio.samples.len(), 800);
    // ADR-0005 AUD1 bytes hashed independently with xxhsum.
    assert_eq!(full.audio.digests.audio, [0x4213_719c_666e_51c4]);
    assert_eq!(full.audio.samples[0], [4096; 2]);
    assert_eq!(full.audio.samples[60], [-4096; 2]);

    for (mode, calls, offered, accepted) in [
        (AudioMode::Batch, 1, 800, 800),
        (AudioMode::SingleSample, 800, 800, 800),
        (AudioMode::ShortThenZero, 2, 1200, 400),
        (AudioMode::Zero, 1, 800, 0),
    ] {
        let mut session = open(mode, false);
        let frame = run(&mut session, PLAY);
        assert_eq!(
            frame.stats,
            AudioStats {
                calls,
                offered,
                accepted
            }
        );
        assert_eq!(frame.video_digest, full.video_digest);
        assert_eq!(frame.audio.samples, full.audio.samples[..accepted]);
        if accepted == 800 {
            assert_eq!(frame.audio.digests.audio, full.audio.digests.audio);
        }
        let mut state = [0xa5; 32];
        session
            .serialize_into(StateContext::File, &mut state)
            .unwrap();
        assert_eq!(state[..8], 1_u64.to_be_bytes());
    }
    let mut sample_core = load(
        "TOP_F5_CORE",
        Content::Data {
            path: None,
            bytes: vec![2],
        },
        HostConfig::default(),
    )
    .unwrap();
    let sample_frame = run(&mut sample_core, PLAY);
    assert_eq!(sample_frame.stats.calls, 800);
    assert_eq!(sample_frame.audio.digests.audio, full.audio.digests.audio);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn fractional_rates_follow_av_and_pcm_changes() {
    let _test = test_lock();
    let mut session = load(
        "TOP_F5_CORE",
        Content::Data {
            path: None,
            bytes: vec![3],
        },
        HostConfig::default(),
    )
    .unwrap();
    let initial = Ratio {
        numerator: 96_001,
        denominator: NonZeroU64::new(2).unwrap(),
    };
    let changed = Ratio {
        numerator: 192_001,
        denominator: NonZeroU64::new(4).unwrap(),
    };
    assert_eq!(session.av_info().sample_rate, initial);
    let audio = run(&mut session, PLAY).audio;
    assert_eq!(audio.first, [0, 400]);
    assert_eq!(audio.rates, [initial, changed]);
    assert_eq!(audio.samples.len(), 800);
    assert_eq!(session.av_info().sample_rate, changed);
    assert_eq!(run(&mut session, PLAY).audio.rates, [changed]);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn refused_load_exposes_the_cores_live_state() {
    let _test = test_lock();
    let mut session = open(AudioMode::Batch, false);
    assert!(!session.caps().preserves_state_on_load_failure);
    let mut state = [0; 32];
    state[..8].copy_from_slice(&5_u64.to_be_bytes());
    state[8] = u8::MAX;
    assert_eq!(
        session.load_state(StateContext::File, StateSource::Bytes(&state)),
        Err(StateError::Invalid)
    );
    assert_eq!(field(&mut session), 5);
}

#[test]
#[ignore = "requires the two C library images built by tools/libretro-fixtures.py"]
fn separate_images_restore_the_same_scripted_continuation() {
    let _test = test_lock();
    let mut first = open(AudioMode::Batch, false);
    assert!(matches!(
        load("TOP_F5_CORE", Content::NoGame, HostConfig::default()),
        Err(LoadError::ImageInUse)
    ));
    let mut second = load("TOP_F5_SECOND_CORE", Content::NoGame, HostConfig::default()).unwrap();

    let mut script = InputScript::default();
    script.set_pad(1, 0, 1 << 8);
    script.set_pad(0, 0, 0);
    script.set_pad(3, 0, 0);
    let baseline = run(&mut second, PLAY);
    assert_eq!(baseline.audio.samples[0], [4096, 4096]);
    assert_eq!(run(&mut first, PLAY).video_digest, baseline.video_digest);
    script.apply(1, &mut first).unwrap();
    let pressed = run(&mut first, PLAY);
    assert_eq!(pressed.audio.samples[0], [-4096, 4096]);
    assert_eq!(
        first.push_event(HostEvent {
            at: Some(Time::md(10)),
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 0
            },
        }),
        Err(EventError::Unsupported)
    );

    let mut state = Saved::default();
    first
        .save_state(StateContext::SameBinary, &mut state)
        .unwrap();
    assert_eq!(state.0[8], 2);
    second
        .load_state(StateContext::SameInstance, StateSource::Bytes(&state.0))
        .unwrap();
    let mut restored = [0; 32];
    second
        .serialize_into(StateContext::File, &mut restored)
        .unwrap();
    assert_eq!(restored[9], 1);

    // The sample payload repeats. Each image keeps its own delivery index.
    assert_eq!(
        second.load_state(StateContext::File, StateSource::Bytes(&state.0[..7])),
        Err(StateError::Invalid)
    );
    script.apply(2, &mut first).unwrap();
    script.apply(3, &mut second).unwrap();
    script.apply(2, &mut second).unwrap();
    let expected = run(&mut first, PLAY);
    let actual = run(&mut second, PLAY);
    assert_eq!(actual.picture, expected.picture);
    assert_eq!(actual.video_digest, expected.video_digest);
    assert_eq!(actual.audio.samples, expected.audio.samples);
    assert_eq!(actual.audio.first, [800]);
    assert_eq!(expected.audio.first, [1600]);
}
