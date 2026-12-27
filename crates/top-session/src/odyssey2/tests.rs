// SPDX-License-Identifier: MPL-2.0
use alloc::{string::ToString, vec::Vec};

use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, CharacterRom, FIRMWARE_LEN, Key, Model, VoiceModule,
};
use top_host_api::{AchievementMemory as _, ControlError};

use super::*;

mod plus;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

const MODELS: [Model; 4] = [
    Model::Odyssey2,
    Model::VideopacG7000,
    Model::PhilipsC52,
    Model::OdysseyBrazil,
];

const B: u16 = 1 << 0;
const UP: u16 = 1 << 4;
const LEFT: u16 = 1 << 6;

/// Sets a red background, counts its starts in R4 and then reads for ever:
/// R7 keyboard row 2, R6 the left joystick, R5 the right one.
fn boot(model: Model) -> Odyssey2Boot {
    let code = [
        0x1c, // $00: INC R4
        0x23, 0xb7, 0x39, // $01: video chip selected
        0xb8, 0xa3, 0x23, 0x20, 0x90, // $04: background red
        0x23, 0xfb, 0x39, // $09: scanner
        0x23, 0xf2, 0x3a, 0x0a, 0xaf, // $0C: row 2
        0x23, 0xf0, 0x3a, 0x08, 0xae, // $11: left joystick
        0x23, 0xf1, 0x3a, 0x08, 0xad, // $16: right joystick
        0x04, 0x0c, // $1B: JMP $00C
    ];
    let mut firmware = Box::new([0; FIRMWARE_LEN]);
    firmware[..code.len()].copy_from_slice(&code);
    Odyssey2Boot {
        model,
        firmware,
        characters: CharacterRom([0; CHARACTER_ROM_LEN]),
        voice: None,
        cartridge: None,
    }
}

fn session(model: Model) -> Odyssey2Session {
    Odyssey2Session::boot(boot(model), NonZeroU64::MIN).unwrap()
}

struct Frames(u64, usize);

impl top_host_api::AudioSink for Frames {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 = batch.first;
        self.1 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run one field and return its picture size, its pixels and its sound.
fn run(session: &mut Odyssey2Session) -> ([u32; 2], Vec<u32>, Frames) {
    let mut frames = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut frames,
        effects: &mut NoEffects,
    };
    assert!(matches!(
        session.run_frame(RETAIN, &mut out),
        RunOutcome::FrameDone
    ));
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    let pixels = frame
        .pixels
        .chunks(frame.pitch as usize)
        .take(frame.height as usize)
        .flat_map(|row| row.chunks_exact(4).take(frame.width as usize))
        .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()) & 0x00ff_ffff)
        .collect();
    ([frame.width, frame.height], pixels, frames)
}

fn event(session: &mut Odyssey2Session, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn pad(port: u32, buttons: u16) -> HostEventKind {
    HostEventKind::Pad { port, buttons }
}

fn keys(held: &[Key], reset: bool) -> HostEventKind {
    let mut rows = [0; 7];
    for key in held {
        rows[usize::from(key.row())] |= 1 << key.column();
    }
    HostEventKind::ScKeyboard { rows, reset }
}

fn swap(value: &str) -> HostEventKind {
    HostEventKind::Option {
        key: ODYSSEY2_SWAP_JOYSTICKS_KEY.into(),
        value: value.into(),
    }
}

/// R7, R6, R5 and R4 of the program.
fn seen(session: &Odyssey2Session) -> [u8; 4] {
    let ram = &session.system().machine().cpu().registers().ram;
    [ram[7], ram[6], ram[5], ram[4]]
}

#[test]
fn a_field_has_a_picture_and_its_sound() {
    for model in MODELS {
        let mut session = session(model);
        let grid = session.system().machine().timebase();
        // The program sets the colour a few lines into the first field.
        run(&mut session);
        for _ in 0..3 {
            let start = session.cut().edge;
            let (size, pixels, sound) = run(&mut session);
            let info = session.av_info();
            let field = session.retained_picture().unwrap().field.unwrap();
            assert_eq!(field.start, Time::odyssey2(start));
            assert_eq!(field.end, session.cut());
            assert_eq!(size, [365, 243]);
            assert_eq!([info.width, info.height], size);
            assert_eq!(pixels.len(), 365 * 243);
            assert!(pixels.iter().all(|&pixel| pixel == 0x0079_0000));
            assert_eq!(
                sound.0 + sound.1 as u64,
                session.system().odyssey2_audio_position()
            );
            assert!(session.digests().is_some());
            // A boundary is a machine cycle, so a field varies by one.
            let length = session.cut().edge - start;
            assert!(length.abs_diff(grid.field()) < grid.machine_cycle());
        }
    }
}

#[test]
fn the_picture_has_the_shape_and_the_rate_of_its_standard() {
    let near = |ratio: Ratio, scaled: u64| {
        let value = ratio.numerator * 1_000 / ratio.denominator.get();
        assert!(value.abs_diff(scaled) <= 1, "{value} is not {scaled}");
    };
    for (model, shape, rate) in [
        (Model::Odyssey2, 1_287, 59_825),
        (Model::OdysseyBrazil, 1_287, 59_825),
        (Model::VideopacG7000, 1_561, 49_701),
        (Model::PhilipsC52, 1_554, 49_919),
    ] {
        let info = session(model).av_info();
        near(info.aspect, shape);
        near(info.fps, rate);
    }
}

#[test]
fn keys_and_joysticks_reach_the_program() {
    let mut session = session(Model::Odyssey2);
    run(&mut session);
    assert_eq!(seen(&session), [0xf2, 0xff, 0xff, 1]);
    event(&mut session, pad(0, UP | B)).unwrap();
    event(&mut session, pad(1, LEFT)).unwrap();
    // The second key is in a row the program does not read.
    event(&mut session, keys(&[Key::T, Key::Enter], false)).unwrap();
    run(&mut session);
    assert_eq!(seen(&session), [0x62, 0xee, 0xf7, 1]);
    event(&mut session, pad(0, 0)).unwrap();
    event(&mut session, keys(&[], false)).unwrap();
    run(&mut session);
    assert_eq!(seen(&session), [0xf2, 0xff, 0xf7, 1]);
}

#[test]
fn the_joysticks_can_be_exchanged_while_one_is_held() {
    let mut session = session(Model::Odyssey2);
    assert_eq!(session.value(ODYSSEY2_SWAP_JOYSTICKS_KEY), Some("off"));
    event(&mut session, pad(0, UP)).unwrap();
    event(&mut session, swap("on")).unwrap();
    assert_eq!(session.value(ODYSSEY2_SWAP_JOYSTICKS_KEY), Some("on"));
    run(&mut session);
    assert_eq!(seen(&session)[1..3], [0xff, 0xfe]);
    event(&mut session, swap("off")).unwrap();
    run(&mut session);
    assert_eq!(seen(&session)[1..3], [0xfe, 0xff]);
    assert_eq!(
        event(&mut session, swap("maybe")),
        Err(EventError::Unsupported)
    );
}

#[test]
fn the_reset_key_acts_once_and_the_power_switch_starts_over() {
    let mut session = session(Model::Odyssey2);
    run(&mut session);
    for (reset, starts) in [(true, 2), (true, 2), (false, 2), (true, 3)] {
        event(&mut session, keys(&[], reset)).unwrap();
        run(&mut session);
        assert_eq!(seen(&session)[3], starts);
    }
    event(&mut session, HostEventKind::Reset(ResetKind::Soft)).unwrap();
    event(&mut session, pad(0, UP)).unwrap();
    run(&mut session);
    assert_eq!(seen(&session), [0xf2, 0xfe, 0xff, 4]);
    event(&mut session, HostEventKind::Reset(ResetKind::PowerOn)).unwrap();
    assert_eq!(session.cut().edge, 0);
    assert!(session.retained_picture().is_none());
    run(&mut session);
    assert_eq!(seen(&session), [0xf2, 0xff, 0xff, 1]);
}

#[test]
fn events_the_console_cannot_take_are_refused() {
    let mut session = session(Model::Odyssey2);
    run(&mut session);
    let before = session.state_hash().unwrap();
    // Row 6, column 8, and position 10, which has no key.
    let matrix = |row: usize, levels| {
        let mut rows = [0; 7];
        rows[row] = levels;
        HostEventKind::ScKeyboard { rows, reset: true }
    };
    for kind in [
        pad(2, 0),
        matrix(6, 1),
        matrix(0, 0x100),
        matrix(1, 1 << 2),
        HostEventKind::DiscEjected(true),
    ] {
        assert_eq!(event(&mut session, kind), Err(EventError::Unsupported));
    }
    let cut = session.cut();
    for (edge, error) in [
        (cut.edge - 1, EventError::Past),
        (cut.edge + 1, EventError::Unsupported),
    ] {
        let at = Some(Time { edge, ..cut });
        let kind = pad(0, UP);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.state_hash().unwrap(), before);
    assert_eq!(session.device(1), Some(ODYSSEY2_JOYSTICK));
    assert_eq!(session.set_device(1, ODYSSEY2_JOYSTICK), Ok(()));
    assert_eq!(
        session.set_device(2, ODYSSEY2_JOYSTICK),
        Err(ControlError::Invalid)
    );
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session(Model::Odyssey2);
    for _ in 0..3 {
        run(&mut session);
    }
    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, pad(1, B)).unwrap();
    let picture = run(&mut session).1;
    let digests = session.digests();
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    event(&mut session, pad(1, B)).unwrap();
    assert_eq!(run(&mut session).1, picture);
    assert_eq!(session.digests(), digests);
    assert_eq!(session.state_hash().unwrap(), changed);

    // A damaged file and one of another console leave the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    assert_eq!(session.state_hash().unwrap(), changed);
}

#[test]
fn a_state_of_another_model_is_refused_by_name() {
    for saved in MODELS {
        let bytes = session(saved).save_bytes(StateContext::File).unwrap();
        for running in MODELS {
            let mut session = session(running);
            let before = session.state_hash().unwrap();
            let result = session.load_bytes(StateContext::File, &bytes);
            // Even where both consoles hold the same ROMs and video chip.
            let expected = if running == saved {
                Ok(())
            } else {
                Err(StateError::Incompatible)
            };
            assert_eq!(result, expected, "{saved:?} in {running:?}");
            assert_eq!(session.state_hash().unwrap(), before);
        }
    }
}

/// A console whose cartridge puts a byte of its own in R3 on every pass, and
/// whose program calls it.
fn cartridge_session() -> Odyssey2Session {
    let mut boot = boot(Model::Odyssey2);
    // $1B: CALL $400; JMP $00C.
    boot.firmware[0x1b..0x1f].copy_from_slice(&[0x94, 0x00, 0x04, 0x0c]);
    let mut dump = vec![0; 0x800];
    // $400: MOV R3,#$11; RET.
    dump[..3].copy_from_slice(&[0xbb, 0x11, 0x83]);
    boot.cartridge = Some(top_core::odyssey2::Cartridge::from_dump(dump).unwrap());
    Odyssey2Session::boot(boot, NonZeroU64::MIN).unwrap()
}

fn codes(list: &[(top_cheats::Kind, &str)]) -> top_cheats::Patches {
    let system = top_cheats::System::Odyssey2;
    top_cheats::Patches::from_patches(
        list.iter()
            .map(|&(kind, code)| top_cheats::decode(system, kind, code).unwrap()),
    )
}

#[test]
fn codes_reach_both_rams_and_the_cartridge() {
    use top_cheats::Kind::{Ram, Rom};
    let byte = |session: &Odyssey2Session, at| session.read_achievement_byte(at).unwrap();
    let mut session = cartridge_session();
    run(&mut session);
    assert_eq!(
        [3, 0x20, 0x40, 0xbf].map(|at| byte(&session, at)),
        [0x11, 0, 0, 0]
    );

    let all = codes(&[
        (Ram, "20:21"),
        (Ram, "40:22"),
        (Ram, "BF:23"),
        (Rom, "1:99"),
    ]);
    session.set_patches(all.clone()).unwrap();
    run(&mut session);
    let patched = [0x99, 0x21, 0x22, 0x23];
    assert_eq!([3, 0x20, 0x40, 0xbf].map(|at| byte(&session, at)), patched);

    // An offset past this cartridge is refused and changes nothing.
    assert!(session.set_patches(codes(&[(Rom, "800:01")])).is_err());
    assert_eq!(session.cheats(), &all);

    // The codes outlive the power switch and are no part of a state's launch.
    session.reset(ResetKind::PowerOn).unwrap();
    run(&mut session);
    assert_eq!([3, 0x20, 0x40, 0xbf].map(|at| byte(&session, at)), patched);
    let bytes = session.save_bytes(StateContext::File).unwrap();
    let mut plain = cartridge_session();
    plain.load_bytes(StateContext::File, &bytes).unwrap();
    run(&mut plain);
    assert_eq!([3, 0x20].map(|at| byte(&plain, at)), [0x11, 0x21]);

    session.set_patches(top_cheats::Patches::new()).unwrap();
    run(&mut session);
    assert_eq!(byte(&session, 3), 0x11);
}

#[test]
fn the_achievement_map_is_the_internal_ram_and_then_the_external_one() {
    let mut session = session(Model::Odyssey2);
    session
        .set_patches(codes(&[
            (top_cheats::Kind::Ram, "3F:0a"),
            (top_cheats::Kind::Ram, "40:0b"),
            (top_cheats::Kind::Ram, "BF:0c"),
        ]))
        .unwrap();
    run(&mut session);
    let before = session.state_hash().unwrap();
    let console = session.achievement_console().unwrap();
    assert_eq!(console.console_id(), 23);
    let mut two = [0; 2];
    assert_eq!(session.read_achievement_memory(0x3f, &mut two), 2);
    assert_eq!(two, [0x0a, 0x0b]);
    let mut tail = [0x99; 3];
    assert_eq!(session.read_achievement_memory(0xbf, &mut tail), 1);
    assert_eq!(tail, [0x0c, 0x99, 0x99]);
    for address in [0xc0, 0x13f, 0x140, u32::MAX] {
        assert_eq!(session.read_achievement_byte(address), None);
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn the_voice_is_part_of_the_launch() {
    let refusal = |internal: Option<&[u8]>| {
        boot(Model::Odyssey2)
            .with_voice(internal, None)
            .err()
            .unwrap()
    };
    let error = refusal(None);
    assert_eq!((error.rom, error.len), (Odyssey2Rom::VoiceInternal, 0x800));
    assert!(error.to_string().starts_with("The Voice needs"));
    assert_eq!(refusal(Some(&[0; 0x800])).found.unwrap().0, 0x800);

    let mut fitted = boot(Model::Odyssey2);
    fitted.voice = Some(VoiceModule {
        internal: Box::new([0; 0x800]),
        rom: Box::new([0; 0x4000]),
    });
    let fitted = Odyssey2Session::boot(fitted, NonZeroU64::MIN).unwrap();
    assert!(fitted.system().machine().speech().is_some());
    let state = fitted.save_bytes(StateContext::File).unwrap();
    // A console without the module is another launch.
    let mut bare = session(Model::Odyssey2);
    assert!(bare.system().machine().speech().is_none());
    assert!(bare.load_bytes(StateContext::File, &state).is_err());
}

#[test]
fn a_missing_or_foreign_rom_is_named_by_its_content() {
    let refusal = |model, firmware, characters| {
        Odyssey2Boot::original(model, firmware, characters, None)
            .err()
            .unwrap()
    };
    for model in MODELS {
        let error = refusal(model, None, None);
        assert_eq!(error.rom, Odyssey2Rom::Firmware);
        assert_eq!((error.len, error.found), (1024, None));
        let text = error.to_string();
        assert!(text.contains(model.firmware().sha1()) && text.contains("1024 bytes"));
    }
    // The right length is not enough. The digest is that of 1,024 zeros.
    let error = refusal(Model::Odyssey2, Some(&[0; 1024]), None);
    assert!(
        error
            .to_string()
            .ends_with("1024 bytes, SHA-1 60cacbf3d72e1e7834203da608037b1bf83b40e8"),
        "{error}"
    );

    let accepted = "415382715455b47b69401b3d60bd8f0036dd7fef";
    assert_eq!(CHARACTER_ROM_SHA1, accepted);
    let own: [u8; 512] = [0; 512];
    let error = boot::identified::<512>(Odyssey2Rom::Characters, accepted, Some(&own)).unwrap_err();
    assert_eq!(error.found.unwrap().0, 512);
    // A dump whose hash is the one wanted is taken.
    let sha1 = "5c3eb80066420002bc3dcc7ca4ab6efad7ed4ae5";
    assert_eq!(
        boot::identified::<512>(Odyssey2Rom::Characters, sha1, Some(&own)),
        Ok(own)
    );
}

#[test]
fn declared_keys_match_legacy_sc_keyboard_for_every_key_pair_and_reset() {
    use top_host_api::{DevicePath, KeySet};

    let mut legacy = session(Model::Odyssey2);
    let mut declared = session(Model::Odyssey2);
    assert_eq!(declared.keys(DevicePath::CONSOLE), Some(&KEYBOARD));
    assert_eq!(declared.keys(DevicePath::port(0)), None);
    assert_eq!(declared.key_state(DevicePath::CONSOLE), Some(KeySet::EMPTY));
    assert_eq!(declared.key_state(DevicePath::port(0)), None);

    let step_both = |legacy: &mut Odyssey2Session,
                     declared: &mut Odyssey2Session,
                     held: &[Key],
                     reset: bool| {
        let mut set = KeySet::EMPTY;
        for &key in held {
            set = set.with(key.code());
        }
        if reset {
            set = set.with(super::keys::ODYSSEY2_RESET);
        }
        event(legacy, keys(held, reset)).unwrap();
        event(
            declared,
            HostEventKind::Keys {
                path: DevicePath::CONSOLE,
                down: set,
            },
        )
        .unwrap();
        assert_eq!(declared.key_state(DevicePath::CONSOLE), Some(set));
        assert_eq!(legacy.key_state(DevicePath::CONSOLE), Some(set));
        run(legacy);
        run(declared);
        assert_eq!(seen(declared), seen(legacy));
        assert_eq!(declared.state_hash().unwrap(), legacy.state_hash().unwrap());
    };

    // Every single key of the matrix, then pairs across rows, then RESET edge.
    for key in Key::ALL {
        step_both(&mut legacy, &mut declared, &[key], false);
    }
    for pair in [
        [Key::Digit1, Key::T],
        [Key::Plus, Key::Enter],
        [Key::Yes, Key::No],
        [Key::A, Key::Clear],
    ] {
        step_both(&mut legacy, &mut declared, &pair, false);
    }
    step_both(&mut legacy, &mut declared, &[Key::T], true);
    step_both(&mut legacy, &mut declared, &[Key::T], true);
    step_both(&mut legacy, &mut declared, &[], false);
    step_both(&mut legacy, &mut declared, &[], true);
    step_both(&mut legacy, &mut declared, &[], false);
    assert_eq!(seen(&declared)[3], 3);
}

#[test]
fn declared_keys_refuse_unknown_paths_codes_and_times_and_read_back_after_load() {
    use top_host_api::{DevicePath, KeySet};

    let mut session = session(Model::Odyssey2);
    run(&mut session);
    let before = session.state_hash().unwrap();

    // Wrong path is `Unsupported`; unwired matrix positions (10, 11) and
    // past-RESET codes are `Refused` (ADR-0067 N2 / `admit_keys`).
    assert_eq!(
        event(
            &mut session,
            HostEventKind::Keys {
                path: DevicePath::port(0),
                down: KeySet::EMPTY.with(Key::Digit1.code()),
            }
        ),
        Err(EventError::Unsupported)
    );
    for code in [10, 11, 49, 63] {
        assert_eq!(
            event(
                &mut session,
                HostEventKind::Keys {
                    path: DevicePath::CONSOLE,
                    down: KeySet::EMPTY.with(code),
                }
            ),
            Err(EventError::Refused)
        );
    }
    let cut = session.cut();
    for (edge, err) in [
        (cut.edge - 1, EventError::Past),
        (cut.edge + 1, EventError::Refused),
    ] {
        assert_eq!(
            session.push_event(HostEvent {
                at: Some(Time { edge, ..cut }),
                kind: HostEventKind::Keys {
                    path: DevicePath::CONSOLE,
                    down: KeySet::EMPTY.with(Key::Digit1.code()),
                },
            }),
            Err(err)
        );
    }
    assert_eq!(session.state_hash().unwrap(), before);

    // key_state reads the loaded matrix after save/load (and clears transient RESET).
    let held = KeySet::EMPTY
        .with(Key::T.code())
        .with(Key::Enter.code())
        .with(super::keys::ODYSSEY2_RESET);
    event(
        &mut session,
        HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down: held,
        },
    )
    .unwrap();
    let saved = session.save_bytes(StateContext::File).unwrap();
    event(
        &mut session,
        HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down: KeySet::EMPTY,
        },
    )
    .unwrap();
    assert_eq!(session.key_state(DevicePath::CONSOLE), Some(KeySet::EMPTY));
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(
        session.key_state(DevicePath::CONSOLE),
        Some(KeySet::EMPTY.with(Key::T.code()).with(Key::Enter.code()))
    );
}
