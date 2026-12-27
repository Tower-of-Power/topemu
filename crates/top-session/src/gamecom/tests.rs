// SPDX-License-Identifier: MPL-2.0
//! The session with programs assembled here by hand. The two firmware
//! images are made in the tests.

use alloc::{string::ToString, sync::Arc};

use top_core::gamecom::{Key, ROWS, STYLUS_DOWN, Sink};
use top_host_api::{AudioSink, Effect, EffectSink, GunInput};
use top_state::file::Directory;

use super::*;

mod debug;

/// Ticks of the warm-up after a reset (ADR-0052 §2).
const WARM_UP: u64 = 524_288;
/// Frames until the first whole picture is shown.
const SETTLE: usize = 5;

/// MOV file, #value.
const fn set(file: u8, value: u8) -> [u8; 3] {
    [0x58, value, file]
}

/// The panel on with its darkest level, 200 lines, and a wave.
fn show_and_play(vertical: u8) -> Media {
    program(
        &[
            set(0x31, 0x07).as_slice(),
            &set(0x32, vertical),
            &set(0x30, 0x81),
            &set(0x60, 0x10),
            &set(0x61, 0x32),
            &set(0x47, 200),
            &set(0x42, 31),
            &set(0x40, 0x81),
            // HALT, then BR T back to it.
            &[0xf1, 0xd8, 0xfd],
        ]
        .concat(),
    )
}

fn program(bytes: &[u8]) -> Media {
    let mut internal = vec![0xff; 0x1000];
    internal[0x20..][..bytes.len()].copy_from_slice(bytes);
    Media {
        internal_rom: internal.into(),
        system_rom: vec![0; 0x4_0000].into(),
        cartridges: [None, None],
    }
}

fn session(media: Media) -> GamecomSession {
    GamecomSession::boot_media(
        Model::Original,
        media,
        GamecomPalette::Grey,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Default)]
struct Pcm {
    first: Vec<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        self.first.push(batch.first);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

const RETAINED: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn frame(session: &mut GamecomSession, pcm: &mut Pcm) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: pcm,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAINED, &mut out);
    let shown = matches!(out.video, VideoOut::Software(_));
    assert_eq!(shown, outcome == RunOutcome::FrameDone);
    outcome
}

fn run(session: &mut GamecomSession, frames: usize) -> Pcm {
    let mut pcm = Pcm::default();
    for _ in 0..frames {
        assert_eq!(frame(session, &mut pcm), RunOutcome::FrameDone);
    }
    pcm
}

fn push(session: &mut GamecomSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn stylus(x: u16, y: u16, down: bool) -> HostEventKind {
    HostEventKind::Gun {
        port: 0,
        secondary: false,
        input: GunInput {
            x,
            y,
            offscreen: false,
            buttons: if down { STYLUS_DOWN } else { 0 },
        },
    }
}

/// The word of the pixel at the top of a column.
fn top_pixel(session: &GamecomSession, column: usize) -> u32 {
    let pixels = session.retained_picture().pixels;
    u32::from_ne_bytes(pixels[4 * column..][..4].try_into().unwrap())
}

fn file(session: &GamecomSession) -> Vec<u8> {
    session.save_bytes(StateContext::File).unwrap()
}

/// Note 6: the message names each image by size and hash.
#[test]
fn missing_firmware_is_named() {
    let unknown: Box<[u8]> = vec![0; 0x1000].into();
    let error = GamecomFirmware::find([unknown]).unwrap_err();
    assert_eq!(
        error,
        GamecomBootError::MissingFirmware(FIRMWARE.to_vec()),
        "an unknown dump is not accepted"
    );
    assert_eq!(
        error.to_string(),
        "The Game.com needs firmware that was not found: internal ROM, 4096 bytes, SHA-1 \
         03368237e8fed4a8724f3b4a1596cf4b17c96d33; system ROM, 262144 bytes, SHA-1 \
         97f782e72d738f4d7b861363266bf46b438d9b50."
    );
}

#[test]
fn a_bad_cartridge_is_refused() {
    let firmware = GamecomFirmware {
        internal: vec![0xff; 0x1000].into(),
        system: vec![0; 0x4_0000].into(),
    };
    let boot = |cartridge: usize| {
        GamecomSession::boot(
            Model::PocketPro,
            firmware.clone(),
            [Some(vec![0; cartridge].into()), None],
            GamecomPalette::default(),
            NonZeroU64::MIN,
        )
        .map(|session| session.model())
    };
    assert_eq!(boot(0x8000), Ok(Model::PocketPro));
    assert_eq!(
        boot(0),
        Err(GamecomBootError::Cartridge(CartridgeError::Empty))
    );
    assert_eq!(
        boot(3),
        Err(GamecomBootError::Cartridge(CartridgeError::NotPowerOfTwo(
            3
        )))
    );
}

/// The order of the two cartridges is part of the machine, so a state of one
/// arrangement is refused by the other.
#[test]
fn a_second_cartridge_makes_another_machine() {
    let firmware = GamecomFirmware {
        internal: vec![0xff; 0x1000].into(),
        system: vec![0; 0x4_0000].into(),
    };
    let image = |fill: u8| Some(vec![fill; 0x8000].into_boxed_slice());
    let boot = |model, cartridges| {
        GamecomSession::boot(
            model,
            firmware.clone(),
            cartridges,
            GamecomPalette::default(),
            NonZeroU64::MIN,
        )
    };
    let mut both = boot(Model::Original, [image(1), image(2)]).unwrap();
    let state = both.save_bytes(StateContext::File).unwrap();
    let state = || StateSource::Bytes(&state);
    both.load_state(StateContext::File, state()).unwrap();
    for other in [[image(1), None], [image(2), image(1)], [image(1), image(3)]] {
        let mut other = boot(Model::Original, other).unwrap();
        assert!(other.load_state(StateContext::File, state()).is_err());
    }
    let refused = boot(Model::PocketPro, [image(1), image(2)]).err().unwrap();
    assert!(
        alloc::format!("{refused:?}").contains("NoSlot(1)"),
        "{refused:?}"
    );
}

/// A session sees the header through the selected cartridge window. Two
/// images with the same header can still be different state and movie media.
#[test]
fn gamecom_session_reads_the_mapped_header_but_identifies_the_whole_image() {
    let boot = |model, len, offset: usize, tail| {
        let code = [
            set(0x23, 0x80).as_slice(), // P37 and P36 are outputs.
            &set(0x17, 0x40),           // Slot one.
            &set(0x27, 0x20),           // Cartridge 40000h at CPU 6000h.
            &[0x38, 0x88, 0x60, 0x1b],  // MOV R1, @601Bh (low byte of program number).
            &[0x39, 0x88, 0xe0, 0x00],  // MOV @E000h, R1.
            &[0xf1, 0xd8, 0xfd],        // HALT loop.
        ]
        .concat();
        let firmware = program(&code);
        let mut image = vec![0; len];
        image[offset + 5..offset + 14].copy_from_slice(b"TigerDMGC");
        image[offset + 27] = 0x5a;
        image[len - 1] = tail;
        GamecomSession::boot(
            model,
            GamecomFirmware {
                internal: firmware.internal_rom,
                system: firmware.system_rom,
            },
            [Some(image.into()), None],
            GamecomPalette::Grey,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    for model in [Model::Original, Model::PocketPro] {
        for (len, offset) in [(0x8000, 0), (0x1c_0000, 0), (0x20_0000, 0x4_0000)] {
            let mut first = boot(model, len, offset, 1);
            first.begin_movie().unwrap();
            run(&mut first, 3);
            assert_eq!(first.extended_ram()[0], 0x5a);
            let movie = Arc::new(first.finish_movie().unwrap());
            let state = file(&first);
            let mut same = boot(model, len, offset, 1);
            same.play_movie(movie.clone()).unwrap();
            run(&mut same, 3);
            assert!(same.movie_finished());
            assert_eq!(file(&same), state);

            let mut other = boot(model, len, offset, 2);
            let before = file(&other);
            assert_eq!(other.play_movie(movie), Err(StateError::Incompatible));
            assert!(
                other
                    .load_state(StateContext::File, StateSource::Bytes(&state))
                    .is_err()
            );
            assert_eq!(file(&other), before);
        }
    }
}

/// Notes 1 to 3.
#[test]
fn frames_have_a_picture_and_575_samples() {
    let mut session = session(show_and_play(0x27));
    let quiet = run(&mut session, 1);
    assert_eq!(top_pixel(&session, 0), 0, "the display is off");
    assert!(quiet.frames.iter().all(|frame| *frame == [0; 2]));
    let pcm = run(&mut session, SETTLE);
    let starts: Vec<_> = (1..=SETTLE as u64).map(|frame| 575 * frame).collect();
    assert_eq!(pcm.first, starts);
    assert_eq!(pcm.frames.len(), 575 * SETTLE);
    let picture = session.retained_picture();
    assert_eq!(
        (picture.width, picture.height, picture.pitch),
        (200, 160, 800)
    );
    assert!(picture.pixels.iter().all(|&byte| byte == 0));
    let rate = session.av_info().fps;
    assert_eq!(
        rate.numerator * GAMECOM_FIELD_TICKS,
        TICKS_PER_SECOND * rate.denominator.get()
    );

    // The wave has both signs and no constant part in the long run.
    let long = run(&mut session, 40).frames;
    let tail = &long[long.len() - 9_600..];
    assert!(tail.iter().any(|frame| frame[0] > 100));
    assert!(tail.iter().any(|frame| frame[0] < -100));
    let sum: i64 = tail.iter().map(|frame| i64::from(frame[0])).sum();
    assert!((sum / 9_600).abs() < 20, "{sum}");
}

/// Note 2: 160 lines leave 40 columns at the lightest level.
#[test]
fn short_picture_and_palette() {
    let mut session = session(show_and_play(0x17));
    run(&mut session, SETTLE);
    assert_eq!(top_pixel(&session, 159), 0);
    assert_eq!(top_pixel(&session, 160), 0x00ff_ffff);
    let option = |key: &str, value: &str| HostEventKind::Option {
        key: key.into(),
        value: value.into(),
    };
    push(&mut session, option(GAMECOM_PALETTE_KEY, "lcd")).unwrap();
    assert_eq!(top_pixel(&session, 159), 0x0026_3024);
    assert_eq!(top_pixel(&session, 160), 0x00c6_d0b0);
    assert_eq!(session.value(GAMECOM_PALETTE_KEY), Some("lcd"));
    for (key, value) in [
        (GAMECOM_PALETTE_KEY, "red"),
        (GAMECOM_MODEL_KEY, "original"),
    ] {
        assert_eq!(
            push(&mut session, option(key, value)),
            Err(EventError::Unsupported)
        );
    }
}

#[test]
fn every_option_has_its_default() {
    let session = session(program(&[0xf1]));
    for option in session.schema() {
        assert!(
            option
                .values
                .iter()
                .any(|value| value.key == option.default)
        );
        assert!(session.value(&option.key).is_some());
    }
    assert_eq!(session.integrity().options.len(), session.schema().len());
}

/// A change that an instruction makes after the target is heard in the next
/// run, at its own time.
#[test]
fn sound_does_not_depend_on_the_cuts() {
    let changes = [(1_000, 300), (5_003, 17), (9_001, 510), (15_000, 0)];
    let play = |targets: &[u64]| {
        let mut audio = present::Audio::new();
        let mut video = present::Picture::new(GamecomPalette::Grey);
        let mut left = &changes[..];
        let mut heard = Vec::new();
        for &target in targets {
            audio.begin(target);
            // One change past the target, as an instruction that crosses it.
            let count = left.partition_point(|&(tick, _)| tick < target + 2_000);
            let (now, later) = left.split_at(count);
            left = later;
            let mut output = present::Output {
                video: &mut video,
                audio: &mut audio,
            };
            for &(tick, level) in now {
                output.sound(tick, level);
            }
            audio.finish(target);
            assert_eq!(audio.first, heard.len() as u64);
            heard.extend_from_slice(&audio.frames);
        }
        heard
    };
    let whole = play(&[20_000]);
    assert_eq!(whole.len(), 20_000 * 5 / 2_304);
    assert_eq!(play(&[4_000, 8_999, 9_000, 20_000]), whole);
}

/// A state can place a cut anywhere on the public grid, including where
/// multiplying an absolute tick by five would overflow.
#[test]
fn gamecom_audio_keeps_sample_indices_and_phase_near_the_horizon() {
    let play = |start: u64| {
        let mut audio = present::Audio::new();
        let mut video = present::Picture::new(GamecomPalette::Grey);
        audio.restore(start, 15);
        audio.begin(start + GAMECOM_FIELD_TICKS);
        let mut output = present::Output {
            video: &mut video,
            audio: &mut audio,
        };
        output.sound(start + 1, 200);
        output.sound(start + 923, 0);
        audio.finish(start + GAMECOM_FIELD_TICKS);
        (audio.first, audio.frames)
    };
    let fields = GamecomTimebase::HORIZON / GAMECOM_FIELD_TICKS - 2;
    let (early, expected) = play(675);
    let (late, actual) = play(fields * GAMECOM_FIELD_TICKS + 675);
    assert_eq!(early, 1);
    assert_eq!(late, 575 * fields + 1);
    assert_eq!(actual.len(), 575);
    assert!(actual.iter().any(|&sample| sample != [0; 2]));
    assert_eq!(actual, expected);
}

#[test]
fn gamecom_session_reports_the_facade_grid_for_both_models() {
    for model in [Model::Original, Model::PocketPro] {
        let mut session = GamecomSession::boot_media(
            model,
            show_and_play(0x27),
            GamecomPalette::Grey,
            NonZeroU64::MIN,
        )
        .unwrap();
        let av = session.av_info();
        assert_eq!((av.width, av.height), (200, 160));
        assert_eq!(av.aspect, ratio(5, 4));
        assert_eq!(av.fps, ratio(1_920, 23));
        assert_eq!(av.sample_rate, ratio(48_000, 1));
        assert_eq!(GamecomSession::ticks_per_second().get(), 22_118_400);
        assert_eq!(GamecomSession::gun_geometry().beam, [200, 160]);
        let pcm = run(&mut session, 2);
        assert_eq!(session.cut(), Time::gamecom(529_920));
        assert_eq!(pcm.first, [0, 575]);
        assert_eq!(pcm.frames.len(), 1_150);
    }
}

/// A finished movie and a refused deadline both stop before audio setup.
/// Retrying must not send the last frame again, even if it was muted.
#[test]
fn gamecom_stopped_frames_never_replay_the_last_audio_batch() {
    let mut source = session(show_and_play(0x27));
    source.begin_movie().unwrap();
    run(&mut source, 1);
    let movie = Arc::new(source.finish_movie().unwrap());
    for audible in [true, false] {
        let mut player = session(show_and_play(0x27));
        player.play_movie(Arc::clone(&movie)).unwrap();
        let mut pcm = Pcm::default();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects: &mut NoEffects,
        };
        let control = RunControl {
            audio: audible,
            ..RETAINED
        };
        assert_eq!(player.run_frame(control, &mut out), RunOutcome::FrameDone);
        assert!(player.movie_finished());
        assert_eq!(pcm.frames.len(), if audible { 575 } else { 0 });
        assert!(player.audio.frames.is_empty());
        let end = player.cut();
        let mut retry = Pcm::default();
        for _ in 0..2 {
            assert_eq!(
                frame(&mut player, &mut retry),
                RunOutcome::Stopped(stopped(end, end))
            );
            assert_eq!(player.cut(), end);
            assert!(retry.first.is_empty() && retry.frames.is_empty());
        }
        player.stop_movie();
        assert_eq!(frame(&mut player, &mut retry), RunOutcome::FrameDone);
        assert_eq!(retry.first, [575]);
        assert_eq!(retry.frames.len(), 575);
    }
}

/// Note 5.
#[test]
fn an_unknown_instruction_stops_until_a_reset() {
    let mut session = session(program(&[0x2d]));
    let mut pcm = Pcm::default();
    assert_eq!(frame(&mut session, &mut pcm), RunOutcome::FrameDone);
    for at in [WARM_UP, WARM_UP] {
        let RunOutcome::Stopped(stop) = frame(&mut session, &mut pcm) else {
            panic!("the run went on");
        };
        assert_eq!(stop.cut, Time::gamecom(at));
        assert!(matches!(
            stop.device_errors[0].diagnostics[0],
            Diagnostic::Evidence(text) if text.contains("U-4422")
        ));
    }
    assert_eq!(pcm.frames.len() as u64, WARM_UP * 5 / 2_304);
    assert_eq!(pcm.first, [0, 575]);
    session.reset(ResetKind::Soft).unwrap();
    // The warm-up runs again, and the cuts are on the grid again.
    assert_eq!(frame(&mut session, &mut pcm), RunOutcome::FrameDone);
    assert_eq!(session.cut().edge, 2 * GAMECOM_FIELD_TICKS);
    assert_eq!(
        session.reset(ResetKind::PowerOn),
        Err(EventError::Unsupported)
    );
}

/// The declared keys and the pad of an older caller hold the same keys, and
/// a movie gets the same record from either.
#[test]
fn declared_keys_are_the_keys_of_the_pad() {
    devices::CONSOLE.validate().unwrap();
    let path = DevicePath::port(0);
    let record = |declared: bool| {
        let mut session = session(program(&[0xf1, 0xd8, 0xfd]));
        session.begin_movie().unwrap();
        for bit in 0..12 {
            let kind = if declared {
                let input = DeviceInput {
                    actions: 1 << bit,
                    ..DeviceInput::default()
                };
                HostEventKind::Device { path, input }
            } else {
                HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << bit,
                }
            };
            push(&mut session, kind).unwrap();
            assert_eq!(session.device_state(path).unwrap().actions, 1 << bit);
            assert_eq!(session.inputs().keys.count_ones(), 1);
            run(&mut session, 1);
        }
        session.finish_movie().unwrap().encode().unwrap()
    };
    assert_eq!(record(true), record(false));

    let mut session = session(program(&[0xf1, 0xd8, 0xfd]));
    let unknown = DeviceInput {
        actions: 1 << 12,
        ..DeviceInput::default()
    };
    for (path, input, error) in [
        (path, unknown, EventError::Refused),
        (
            DevicePath::port(1),
            DeviceInput::default(),
            EventError::Unsupported,
        ),
    ] {
        assert_eq!(
            push(&mut session, HostEventKind::Device { path, input }),
            Err(error)
        );
    }
}

/// ADR-0065 E2 and R2. A rejected event cannot release a key, move the
/// stylus or get into the recording, even when it contains a valid part.
#[test]
fn gamecom_rejects_bad_samples_before_changing_either_input() {
    let mut session = session(program(&[0xf1, 0xd8, 0xfd]));
    run(&mut session, 1);
    let path = DevicePath::port(0);
    let device = |path, input| HostEventKind::Device { path, input };
    let keys = DeviceInput {
        actions: 1 << 8,
        ..DeviceInput::default()
    };
    let cut = session.cut();
    session
        .push_event(HostEvent {
            at: Some(cut),
            kind: device(path, keys),
        })
        .unwrap();
    push(&mut session, stylus(199, 159, true)).unwrap();
    let before = file(&session);
    session.begin_movie().unwrap();
    let release = device(path, DeviceInput::default());
    for (at, error) in [
        (Time::gamecom(cut.edge - 1), EventError::Past),
        (Time::gamecom(cut.edge + 1), EventError::Refused),
        (Time::md(cut.edge), EventError::Refused),
    ] {
        let result = session.push_event(HostEvent {
            at: Some(at),
            kind: release.clone(),
        });
        assert_eq!(result, Err(error));
    }
    let gap = DevicePath {
        sockets: [0, 1, 0],
        ..path
    };
    let mut axis = keys;
    axis.axes[7] = 1;
    let mut extra = keys;
    extra.actions |= 1 << 31;
    for kind in [device(gap, keys), device(path, axis), device(path, extra)] {
        assert_eq!(push(&mut session, kind), Err(EventError::Refused));
    }
    for (port, secondary) in [(0, true), (1, false)] {
        let kind = HostEventKind::Gun {
            port,
            secondary,
            input: GunInput::default(),
        };
        assert_eq!(push(&mut session, kind), Err(EventError::Unsupported));
    }
    assert!(session.finish_movie().unwrap().events.is_empty());
    assert_eq!(file(&session), before);
}

/// A movie can end immediately after a lift, before another frame is
/// requested. Both the keys and the exact sample must match at that cut.
#[test]
fn gamecom_movie_applies_the_last_key_and_stylus_changes_at_its_end() {
    let boot = || session(program(&[0xf1, 0xd8, 0xfd]));
    for fields in [0, 2] {
        let mut live = boot();
        live.begin_movie().unwrap();
        push(&mut live, stylus(192, 144, true)).unwrap();
        let pad = HostEventKind::Pad {
            port: 0,
            buttons: 1,
        };
        push(&mut live, pad).unwrap();
        run(&mut live, fields);
        let release = HostEventKind::Device {
            path: DevicePath::port(0),
            input: DeviceInput::default(),
        };
        for kind in [stylus(199, 159, true), release, stylus(199, 159, false)] {
            push(&mut live, kind.clone()).unwrap();
            push(&mut live, kind).unwrap();
        }
        let movie = live.finish_movie().unwrap();
        assert_eq!(movie.events.len(), 5);
        let encoded = movie.encode().unwrap();
        let mut player = boot();
        player
            .play_movie(Arc::new(GamecomMovie::decode(&encoded).unwrap()))
            .unwrap();
        run(&mut player, fields);
        assert!(player.movie_finished());
        assert_eq!(player.cut(), live.cut());
        assert_eq!(file(&player), file(&live));
        assert_eq!(
            push(&mut player, stylus(1, 2, true)),
            Err(EventError::Refused)
        );
        assert!(matches!(
            frame(&mut player, &mut Pcm::default()),
            RunOutcome::Stopped(_)
        ));
        assert_eq!(file(&player), file(&live));
    }
}

/// Note 4.
#[test]
fn keys_and_stylus() {
    let mut session = session(program(&[0xf1, 0xd8, 0xfd]));
    let pad = |buttons| HostEventKind::Pad { port: 0, buttons };
    push(&mut session, pad(1 << 6 | 1 << 8)).unwrap();
    push(&mut session, stylus(199, 3, true)).unwrap();
    let held = session.inputs();
    assert_eq!(held.keys, Key::Left.mask() | Key::A.mask());
    assert_eq!((held.pointer.x, held.pointer.y), (199, 3));
    assert_eq!(held.pointer.buttons, STYLUS_DOWN);
    // All keys can be reached, each from its own button.
    assert_eq!(devices::keys(u16::MAX.into()), 0x0fff);
    run(&mut session, 1);
    assert_eq!(session.inputs(), held);

    let at = |edge| HostEvent {
        at: Some(Time::gamecom(edge)),
        kind: pad(0),
    };
    assert_eq!(session.push_event(at(1)), Err(EventError::Past));
    let later = GAMECOM_FIELD_TICKS + 1;
    assert_eq!(session.push_event(at(later)), Err(EventError::Unsupported));
    assert_eq!(session.inputs(), held);
    session.push_event(at(GAMECOM_FIELD_TICKS)).unwrap();
    assert_eq!(session.inputs().keys, 0);
    let second = HostEventKind::Pad {
        port: 1,
        buttons: 0,
    };
    assert_eq!(push(&mut session, second), Err(EventError::Unsupported));
}

#[test]
fn a_loaded_state_goes_on_like_the_saved_one() {
    let mut session = session(show_and_play(0x27));
    run(&mut session, 4);
    push(&mut session, stylus(20, 30, true)).unwrap();
    for context in [StateContext::File, StateContext::SameBinary] {
        let saved = session.save_bytes(context).unwrap();
        let cut = session.cut();
        let expected = run(&mut session, 3);
        let end = file(&session);
        let picture = session.retained_picture().pixels.to_vec();

        let bytes = StateSource::Bytes(&saved);
        session.load_state(context, bytes).unwrap();
        assert_eq!(session.cut(), cut);
        assert_eq!(session.inputs().pointer.x, 20);
        let again = run(&mut session, 3);
        assert_eq!(again.first, expected.first);
        assert_eq!(again.frames.len(), expected.frames.len());
        assert_eq!(file(&session), end);
        assert_eq!(session.retained_picture().pixels, picture);

        // A refused state changes nothing.
        let half = StateSource::Bytes(&saved[..saved.len() / 2]);
        assert!(session.load_state(context, half).is_err());
        assert_eq!(file(&session), end);
    }
    let mut other = super::GamecomSession::boot_media(
        Model::PocketPro,
        show_and_play(0x27),
        GamecomPalette::Grey,
        NonZeroU64::MIN,
    )
    .unwrap();
    let foreign = file(&session);
    let foreign = StateSource::Bytes(&foreign);
    assert!(other.load_state(StateContext::File, foreign).is_err());
    assert_eq!(other.cut().edge, 0);
}

#[test]
fn a_slot_has_a_label_and_a_picture() {
    let mut session = session(show_and_play(0x27));
    assert!(session.save_named_slot("early").is_err());
    run(&mut session, SETTLE);
    let slot = session.save_named_slot("Level 2").unwrap();
    let expected = file(&session);
    let mut directory = Directory::new(64);
    let info = crate::inspect_slot(&slot, &mut directory).unwrap();
    assert_eq!((info.label, info.field), ("Level 2", SETTLE as u64 - 1));
    assert!(info.thumbnail_rgb.iter().all(|&byte| byte == 0));
    run(&mut session, 1);
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(file(&session), expected);
}

#[test]
fn rewind_brings_state_and_picture_back() {
    let mut session = session(show_and_play(0x27));
    assert!(session.configure_rewind(1 << 24, 30));
    let mut cuts = Vec::new();
    for _ in 0..SETTLE + 2 {
        run(&mut session, 1);
        session.capture_rewind().unwrap();
        cuts.push((file(&session), session.retained_picture().pixels.to_vec()));
    }
    session.rewind(2).unwrap();
    let (state, picture) = &cuts[SETTLE - 1];
    assert_eq!(file(&session), *state);
    assert_eq!(session.retained_picture().pixels, picture);
    run(&mut session, 1);
    assert_eq!(file(&session), cuts[SETTLE].0);
    assert!(session.rewind(100).is_err());
}

/// A tap shorter than a frame boundary pair, then a drag.
#[test]
fn a_movie_plays_the_same_run() {
    let mut session = session(show_and_play(0x27));
    run(&mut session, 2);
    session.begin_movie().unwrap();
    let steps = [
        Some(stylus(40, 40, true)),
        Some(stylus(40, 40, false)),
        None,
        Some(stylus(10, 100, true)),
        Some(stylus(60, 101, true)),
        Some(stylus(120, 102, true)),
        Some(HostEventKind::Reset(ResetKind::Soft)),
        Some(HostEventKind::Pad {
            port: 0,
            buttons: 1,
        }),
    ];
    for step in steps {
        if let Some(kind) = step {
            push(&mut session, kind).unwrap();
        }
        run(&mut session, 1);
    }
    let state = StateSource::Bytes(&[]);
    assert_eq!(
        session.load_state(StateContext::File, state),
        Err(StateError::Refused)
    );
    let movie = session.finish_movie().unwrap();
    assert_eq!(movie.events.len(), 7);
    let end = file(&session);
    let bytes = movie.encode().unwrap();
    let mut damaged = bytes.clone();
    damaged[40] ^= 1;
    assert!(GamecomMovie::decode(&damaged).is_err());

    let movie = Arc::new(GamecomMovie::decode(&bytes).unwrap());
    let mut other = super::tests::session(show_and_play(0x27));
    other.play_movie(Arc::clone(&movie)).unwrap();
    assert_eq!(other.cut(), movie.start());
    assert_eq!(
        push(&mut other, stylus(1, 1, true)),
        Err(EventError::Refused)
    );
    run(&mut other, steps_len(&movie));
    assert!(other.movie_finished());
    assert!(matches!(
        frame(&mut other, &mut Pcm::default()),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(file(&other), end);
    other.stop_movie();
    push(&mut other, stylus(1, 1, true)).unwrap();
    run(&mut other, 1);

    let mut foreign = super::tests::session(show_and_play(0x17));
    assert_eq!(foreign.play_movie(movie), Err(StateError::Incompatible));
}

fn steps_len(movie: &GamecomMovie) -> usize {
    usize::try_from((movie.end().edge - movie.start().edge) / GAMECOM_FIELD_TICKS).unwrap()
}

/// The player's pause ends the frame that was running, and shows it.
#[test]
fn a_player_pause_waits_for_the_end_of_the_frame() {
    let mut session = session(show_and_play(0x27));
    session.pause_handle().request_field_boundary();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Pcm::default(),
        effects: &mut NoEffects,
    };
    let RunOutcome::Stopped(stop) = session.run_frame(RETAINED, &mut out) else {
        panic!("the pause was lost");
    };
    assert!(matches!(out.video, VideoOut::Software(_)));
    assert!(stop.field_finalized && stop.stops.is_empty());
    assert_eq!(stop.cut.edge, GAMECOM_FIELD_TICKS);
    run(&mut session, 1);
}

#[test]
fn a_pause_is_taken_once_between_frames() {
    let mut session = session(show_and_play(0x27));
    run(&mut session, 1);
    let cut = session.cut();
    session.pause_handle().request();
    let stop = frame(&mut session, &mut Pcm::default());
    assert_eq!(stop, RunOutcome::Stopped(stopped(cut, cut)));
    run(&mut session, 1);
}

#[test]
fn the_pointer_uses_picture_pixels() {
    let geometry = GamecomSession::gun_geometry();
    assert_eq!(geometry.source, [WIDTH, HEIGHT]);
    assert_eq!(usize::from(geometry.beam[1]), ROWS);
}

/// A program puts one byte at `E010h`. The file, a later start and the reset
/// button have it, and a state of another console takes it away from the file.
#[test]
fn the_extended_ram_is_offered_for_the_file_and_the_next_start() {
    let writer = || {
        program(
            &[
                set(2, 0xe0).as_slice(),
                &set(3, 0x10),
                &set(4, 0x5a),
                // MOV @RR2, R4, then HALT and BR T back to it.
                &[0x39, 0x22, 0xf1, 0xd8, 0xfd],
            ]
            .concat(),
        )
    };
    let mut first = session(writer());
    let new = file(&first);
    assert_eq!(first.saves().offer(EXTENDED_RAM), None);
    // The frame that writes the byte is one that may be taken back.
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAINED
    };
    for _ in 0..2 {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Pcm::default(),
            effects: &mut NoEffects,
        };
        assert_eq!(
            first.run_frame(speculative, &mut out),
            RunOutcome::FrameDone
        );
    }
    assert_eq!(first.extended_ram()[0x10], 0x5a);
    assert_eq!(first.saves().offer(EXTENDED_RAM), None);
    run(&mut first, 1);
    let ram = first.saves().offer(EXTENDED_RAM).unwrap().image.to_vec();
    assert_eq!((ram.len(), ram[0x10]), (0x2000, 0x5a));
    assert_eq!(first.extended_ram(), ram);

    let kept = |bytes: &[u8]| {
        let grey = GamecomPalette::Grey;
        let one = NonZeroU64::MIN;
        GamecomSession::boot_kept(Model::Original, writer(), Some(bytes), grey, one)
    };
    let mut next = kept(&ram).unwrap();
    run(&mut next, 2);
    next.reset(ResetKind::Soft).unwrap();
    assert_eq!(next.extended_ram(), ram);
    assert_eq!(next.saves().offer(EXTENDED_RAM), None);

    next.load_state(StateContext::File, StateSource::Bytes(&new))
        .unwrap();
    assert_eq!(next.extended_ram(), [0; 0x2000]);
    assert!(next.saves().detached(EXTENDED_RAM).is_some());

    assert!(kept(&ram[1..]).is_err());
}
