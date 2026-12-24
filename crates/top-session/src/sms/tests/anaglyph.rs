// SPDX-License-Identifier: MPL-2.0
use super::*;

const LEFT: (Option<ShutterEye>, u8, u8) = (Some(ShutterEye::Left), 0x39, 0x27);
const RIGHT: (Option<ShutterEye>, u8, u8) = (Some(ShutterEye::Right), 0x16, 0x2d);
const LEFT_NEW: (Option<ShutterEye>, u8, u8) = (Some(ShutterEye::Left), 0x3b, 0x25);

fn program(fields: &[(Option<ShutterEye>, u8, u8)]) -> Vec<u8> {
    let mut rom = vec![0xf3]; // DI: V counter polling drives the fixture.
    for &(eye, top, bottom) in fields {
        // Wait for line $e0 in VBlank before setting the next eye and its
        // top stripe. Then change the backdrop halfway through the picture.
        wait_line(&mut rom, 0xe0);
        if let Some(eye) = eye {
            rom.extend([0x3e, u8::from(eye == ShutterEye::Left), 0x32, 0xf8, 0xff]);
        }
        backdrop(&mut rom, top);
        wait_line(&mut rom, 0x60);
        backdrop(&mut rom, bottom);
    }
    rom.push(0x76); // HALT
    rom
}

fn wait_line(rom: &mut Vec<u8>, line: u8) {
    // IN A,($7e); CP line; JR NZ,-6.
    rom.extend([0xdb, 0x7e, 0xfe, line, 0x20, 0xfa]);
}

fn backdrop(rom: &mut Vec<u8>, colour: u8) {
    // Point the VDP at CRAM 16 and write the backdrop colour.
    rom.extend([
        0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, 0x3e, colour, 0xd3, 0xbe,
    ]);
}

fn option(session: &mut SmsSession, key: &str, value: &str) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        })
        .unwrap();
}

fn field(session: &mut SmsSession) -> ([u32; 2], u64) {
    field_with_phase(session, ExecutionPhase::Retained)
}

fn field_with_phase(session: &mut SmsSession, phase: ExecutionPhase) -> ([u32; 2], u64) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Pcm::default(),
        effects: &mut Effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: false,
                audio_never_needed: false,
                phase,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    (samples(&out.video), session.surface_digest().unwrap().value)
}

fn samples(video: &VideoOut<'_>) -> [u32; 2] {
    let VideoOut::Software(frame) = video else {
        panic!("expected a new software picture");
    };
    [32, 160].map(|row| {
        let start = row * frame.pitch as usize + 32 * 4;
        let pixel = frame.pixels[start..start + 4].try_into().unwrap();
        if cfg!(target_endian = "little") {
            u32::from_le_bytes(pixel)
        } else {
            u32::from_be_bytes(pixel)
        }
    })
}

#[test]
fn segascope_off_holds_one_full_colour_eye_without_changing_machine_state() {
    let rom = program(&[LEFT, RIGHT, LEFT_NEW, RIGHT]);
    let mut off = boot(SMS, &rom, 1);
    let mut alternating = boot(SMS, &rom, 1);
    option(&mut alternating, SMS_GLASSES_KEY, "on");
    option(&mut alternating, SMS_3D_KEY, "both");
    field(&mut off);
    field(&mut alternating);
    let left = field(&mut off);
    assert_eq!(left.0, [0x0055_aaff, 0x00ff_55aa]);
    assert_eq!(field(&mut alternating), left);
    assert_eq!(field(&mut off), left);
    assert_eq!(field(&mut alternating).0, [0x00aa_5555, 0x0055_ffaa]);
    let updated = field(&mut off);
    assert_eq!(updated.0, [0x00ff_aaff, 0x0055_55aa]);
    assert_eq!(field(&mut alternating), updated);
    assert_eq!(field(&mut off), updated);
    field(&mut alternating);
    assert_eq!(off.digests(), alternating.digests());
    assert_eq!(
        bytes(&mut off, StateContext::SameBinary),
        bytes(&mut alternating, StateContext::SameBinary)
    );
}

#[test]
fn segascope_off_does_not_freeze_software_without_a_recent_stereo_pair() {
    let rom = program(&[LEFT, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, LEFT_NEW, RIGHT]);
    let mut off = boot(SMS, &rom, 1);
    field(&mut off);
    let left = field(&mut off);
    for _ in 0..4 {
        assert_eq!(field(&mut off), left);
    }
    assert_eq!(field(&mut off).0, [0x00aa_5555, 0x0055_ffaa]);
    let updated = field(&mut off);
    assert_eq!(updated.0, [0x00ff_aaff, 0x0055_55aa]);
    assert_eq!(field(&mut off), updated);

    // A WRAM write that leaves only one shutter value must not suppress video.
    let rom = program(&[RIGHT, (Some(ShutterEye::Right), LEFT.1, LEFT.2), RIGHT]);
    let mut off = boot(SMS, &rom, 1);
    let mut alternating = boot(SMS, &rom, 1);
    option(&mut alternating, SMS_GLASSES_KEY, "on");
    option(&mut alternating, SMS_3D_KEY, "both");
    for _ in 0..4 {
        assert_eq!(field(&mut off), field(&mut alternating));
    }
}

#[test]
fn segascope_off_discards_history_on_load_and_ignores_speculative_eyes() {
    let rom = program(&[LEFT, RIGHT, LEFT_NEW, RIGHT]);
    let mut session = boot(SMS, &rom, 1);
    field(&mut session);
    let left = field(&mut session);
    let state = bytes(&mut session, StateContext::SameBinary);
    assert_eq!(field(&mut session), left);
    session
        .load_state(StateContext::SameBinary, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(field(&mut session).0, [0x00aa_5555, 0x0055_ffaa]);

    let mut session = boot(SMS, &rom, 1);
    field(&mut session);
    field_with_phase(&mut session, ExecutionPhase::Speculative);
    assert_eq!(field(&mut session).0, [0x00aa_5555, 0x0055_ffaa]);
    let updated = field(&mut session);
    assert_eq!(field(&mut session), updated);
}

#[test]
fn segascope_off_remembers_an_eye_when_video_delivery_is_skipped() {
    let mut session = boot(SMS, &program(&[LEFT, RIGHT]), 1);
    field(&mut session);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Pcm::default(),
        effects: &mut Effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    assert_eq!(out.video, VideoOut::None);
    assert_eq!(field(&mut session).0, [0x0055_aaff, 0x00ff_55aa]);
}

#[test]
fn segascope_anaglyph_goldens() {
    let rom = program(&[LEFT, RIGHT, LEFT, RIGHT]);
    let cases = [
        (
            "anaglyph-red-blue",
            "colour",
            [0x0055_0055, 0x00ff_00aa],
            0x872c_8db2_ec7c_88c2,
        ),
        (
            "anaglyph-red-blue",
            "half-colour",
            [0x009a_0055, 0x0092_00aa],
            0xdbf8_1f87_a98d_33b0,
        ),
        (
            "anaglyph-red-cyan",
            "colour",
            [0x0055_5555, 0x00ff_ffaa],
            0xabfc_d834_a8f3_cdd1,
        ),
        (
            "anaglyph-red-cyan",
            "half-colour",
            [0x009a_5555, 0x0092_ffaa],
            0x8f31_ea55_2242_f9bf,
        ),
        (
            "anaglyph-green-magenta",
            "colour",
            [0x00aa_aa55, 0x0055_55aa],
            0x2118_3214_9a62_a086,
        ),
        (
            "anaglyph-green-magenta",
            "half-colour",
            [0x00aa_9a55, 0x0055_92aa],
            0xd196_7420_4355_1211,
        ),
    ];
    let mut off = boot(SMS, &rom, 1);
    for _ in 0..5 {
        field(&mut off);
    }
    let off_state = bytes(&mut off, StateContext::SameBinary);

    for (mode, colour, expected, expected_hash) in cases {
        let mut session = boot(SMS, &rom, 1);
        option(&mut session, SMS_GLASSES_KEY, "on");
        option(&mut session, SMS_3D_KEY, mode);
        option(&mut session, SMS_ANAGLYPH_COLOUR_KEY, colour);
        field(&mut session); // Initial field has no shutter write at picture start.
        assert_eq!(field(&mut session).0, [0x0055_aaff, 0x00ff_55aa]);
        let (samples, golden) = field(&mut session);
        assert_eq!(samples, expected, "{mode}, {colour}");
        assert_eq!(golden, expected_hash, "{mode}, {colour}");
        // The next two fields repeat the same patterns with both eye orders.
        for _ in 0..2 {
            assert_eq!(field(&mut session).0, expected);
        }
        assert_eq!(session.digests(), off.digests());
        assert_eq!(bytes(&mut session, StateContext::SameBinary), off_state);
    }
}

#[test]
fn segascope_anaglyph_without_shutter_writes_matches_off() {
    let rom = program(&[(None, LEFT.1, LEFT.2), (None, RIGHT.1, RIGHT.2)]);
    let mut off = boot(SMS, &rom, 1);
    let mut anaglyph = boot(SMS, &rom, 2);
    option(&mut anaglyph, SMS_GLASSES_KEY, "on");
    for _ in 0..4 {
        assert_eq!(field(&mut anaglyph), field(&mut off));
    }
}

#[test]
fn segascope_anaglyph_pairs_latest_eye_at_irregular_cadence() {
    let mut session = boot(SMS, &program(&[RIGHT, LEFT, LEFT_NEW, RIGHT]), 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    field(&mut session);
    assert_eq!(field(&mut session).0[0], 0x00aa_5555);
    assert_eq!(field(&mut session).0[0], 0x0055_0055);
    assert_eq!(field(&mut session).0[0], 0x00ff_0055);
    assert_eq!(field(&mut session).0[0], 0x00ff_0055);
}

#[test]
fn segascope_anaglyph_discards_stale_eyes_and_recovers() {
    let rom = program(&[RIGHT, LEFT, LEFT, LEFT, LEFT, LEFT, RIGHT]);
    let mut session = boot(SMS, &rom, 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    field(&mut session);
    field(&mut session);
    for _ in 0..4 {
        assert_eq!(field(&mut session).0[0], 0x0055_0055);
    }
    assert_eq!(field(&mut session).0[0], 0x0055_aaff);
    assert_eq!(field(&mut session).0[0], 0x0055_0055);
}

#[test]
fn segascope_anaglyph_rebuilds_after_load() {
    let rom = program(&[RIGHT, LEFT, LEFT_NEW, RIGHT]);
    for context in [StateContext::File, StateContext::SameBinary] {
        let mut session = boot(SMS, &rom, 1);
        option(&mut session, SMS_GLASSES_KEY, "on");
        field(&mut session);
        field(&mut session);
        assert_eq!(field(&mut session).0[0], 0x0055_0055);
        let state = bytes(&mut session, context);
        assert_eq!(field(&mut session).0[0], 0x00ff_0055);
        session
            .load_state(context, StateSource::Bytes(&state))
            .unwrap();
        assert_eq!(field(&mut session).0[0], 0x00ff_aaff);
        assert_eq!(field(&mut session).0[0], 0x00ff_0055);
    }
}

#[test]
fn segascope_anaglyph_excludes_speculative_eyes() {
    let rom = program(&[RIGHT, LEFT, LEFT_NEW, RIGHT]);
    let mut session = boot(SMS, &rom, 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    field(&mut session);
    assert_eq!(
        field_with_phase(&mut session, ExecutionPhase::Speculative).0[0],
        0x00aa_5555,
    );
    assert_eq!(field(&mut session).0[0], 0x0055_aaff);
    assert_eq!(field(&mut session).0[0], 0x00ff_aaff);
    assert_eq!(field(&mut session).0[0], 0x00ff_0055);
}

#[test]
fn segascope_anaglyph_keeps_history_across_a_speculative_slot_restore() {
    let rom = program(&[LEFT, RIGHT]);
    let mut session = boot(SMS, &rom, 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    field(&mut session);
    assert_eq!(field(&mut session).0[0], 0x0055_aaff);

    let mut slot = session.new_slot();
    session.save_slot(&mut slot).unwrap();
    assert_eq!(
        field_with_phase(&mut session, ExecutionPhase::Speculative).0[0],
        0x00aa_5555,
    );
    session.load_slot(&mut slot).unwrap();
    assert_eq!(field(&mut session).0[0], 0x0055_0055);
}

#[test]
fn segascope_anaglyph_debugger_field_step_and_reset() {
    let rom = program(&[RIGHT, LEFT, LEFT_NEW, RIGHT]);
    let mut session = boot(SMS, &rom, 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    field(&mut session);
    field(&mut session);

    session
        .probe()
        .unwrap()
        .step(top_host_api::StepUnit::Field)
        .unwrap();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Pcm::default(),
        effects: &mut Effects,
    };
    let stopped = session.run_frame(
        RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    );
    assert!(matches!(stopped, RunOutcome::Stopped(reason) if reason.field_finalized));
    assert_eq!(samples(&out.video)[0], 0x0055_0055);

    session.reset(ResetKind::Soft).unwrap();
    let mut fresh = boot(SMS, &rom, 2);
    option(&mut fresh, SMS_GLASSES_KEY, "on");
    for _ in 0..4 {
        assert_eq!(field(&mut session), field(&mut fresh));
    }
}

#[test]
fn segascope_swap_eyes_exchanges_anaglyph_lenses_without_changing_state() {
    let rom = program(&[LEFT, RIGHT, LEFT, RIGHT]);
    for (mode, colour, expected) in [
        ("anaglyph-red-blue", "colour", [0x00aa_00ff, 0x0055_00aa]),
        ("anaglyph-red-cyan", "colour", [0x00aa_aaff, 0x0055_55aa]),
        (
            "anaglyph-green-magenta",
            "colour",
            [0x0055_55ff, 0x00ff_ffaa],
        ),
        (
            "anaglyph-red-blue",
            "half-colour",
            [0x006e_00ff, 0x00c2_00aa],
        ),
        (
            "anaglyph-red-cyan",
            "half-colour",
            [0x006e_aaff, 0x00c2_55aa],
        ),
        (
            "anaglyph-green-magenta",
            "half-colour",
            [0x0055_6eff, 0x00ff_c2aa],
        ),
    ] {
        let mut session = boot(SMS, &rom, 1);
        let mut normal = boot(SMS, &rom, 1);
        option(&mut session, SMS_GLASSES_KEY, "on");
        option(&mut session, SMS_3D_KEY, mode);
        option(&mut session, SMS_ANAGLYPH_COLOUR_KEY, colour);
        // Build history before changing the presentation assignment live.
        for _ in 0..3 {
            field(&mut session);
            field(&mut normal);
        }
        option(&mut session, SMS_SWAP_EYES_KEY, "on");
        for _ in 0..2 {
            assert_eq!(field(&mut session).0, expected, "{mode}, {colour}");
            field(&mut normal);
        }
        assert_eq!(session.digests(), normal.digests());
        assert_eq!(
            bytes(&mut session, StateContext::SameBinary),
            bytes(&mut normal, StateContext::SameBinary)
        );
    }
}

/// The samples of a new picture, or `None` for a repeat. Its sound plays anyway.
fn delivery(session: &mut SmsSession, video: bool) -> Option<[u32; 2]> {
    let mut pcm = Pcm::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut Effects,
    };
    let control = RunControl {
        video,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    let shown = (out.video != VideoOut::Duplicate && video).then(|| samples(&out.video));
    assert!(!pcm.0.is_empty());
    shown
}

const LEFT_PICTURE: Option<[u32; 2]> = Some([0x0055_aaff, 0x00ff_55aa]);
const RIGHT_PICTURE: Option<[u32; 2]> = Some([0x00aa_5555, 0x0055_ffaa]);

/// A session on the left eye only, before a field of the right eye.
fn left_eye_only() -> SmsSession {
    let rom = program(&[LEFT, RIGHT, LEFT, RIGHT, LEFT, RIGHT, LEFT, RIGHT]);
    let mut session = boot(SMS, &rom, 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    option(&mut session, SMS_3D_KEY, "left");
    assert!(session.configure_rewind(16 << 20, 8));
    // The first field has no shutter write at its start.
    assert!(delivery(&mut session, true).is_some());
    for expected in [LEFT_PICTURE, None, LEFT_PICTURE] {
        assert_eq!(delivery(&mut session, true), expected);
        session.capture_rewind().unwrap().unwrap();
    }
    session
}

fn assert_starts_with_the_right_eye(session: &mut SmsSession, event: &str) {
    for expected in [RIGHT_PICTURE, LEFT_PICTURE, None] {
        assert_eq!(delivery(session, true), expected, "after {event}");
    }
}

#[test]
fn a_one_eye_view_never_repeats_a_picture_of_an_older_timeline() {
    for context in [StateContext::File, StateContext::SameBinary] {
        let mut session = left_eye_only();
        let state = bytes(&mut session, context);
        assert_eq!(delivery(&mut session, true), None);
        session
            .load_state(context, StateSource::Bytes(&state))
            .unwrap();
        assert_starts_with_the_right_eye(&mut session, "a load");
    }

    let mut session = left_eye_only();
    assert_eq!(delivery(&mut session, true), None);
    session.capture_rewind().unwrap().unwrap();
    session.rewind(1).unwrap();
    assert_starts_with_the_right_eye(&mut session, "a rewind");

    let mut session = left_eye_only();
    option(&mut session, SMS_3D_KEY, "both");
    option(&mut session, SMS_3D_KEY, "left");
    assert_starts_with_the_right_eye(&mut session, "an option change");

    let mut session = left_eye_only();
    session.reset(ResetKind::Soft).unwrap();
    assert!(delivery(&mut session, true).is_some(), "after a reset");
}

#[test]
fn a_one_eye_view_does_not_freeze_on_a_program_that_stays_on_the_other_eye() {
    let mut session = boot(SMS, &program(&[LEFT, RIGHT]), 1);
    option(&mut session, SMS_GLASSES_KEY, "on");
    option(&mut session, SMS_3D_KEY, "left");
    delivery(&mut session, true);
    assert_eq!(delivery(&mut session, true), LEFT_PICTURE);
    for _ in 0..4 {
        assert_eq!(delivery(&mut session, true), None);
    }
    for _ in 0..4 {
        assert!(delivery(&mut session, true).is_some());
    }
}

#[test]
fn run_ahead_keeps_a_one_eye_view_on_its_eye() {
    let mut session = left_eye_only();
    // Each turn runs a field unseen, shows the next one and takes it back.
    // The first shown field is of the left eye.
    for expected in [LEFT_PICTURE, None, LEFT_PICTURE, None] {
        delivery(&mut session, false);
        let state = bytes(&mut session, StateContext::SameBinary);
        assert_eq!(delivery(&mut session, true), expected);
        session.load_runahead_state(&state).unwrap();
    }
}

#[test]
fn a_game_gear_mode_without_a_known_picture_blanks_the_screen_once() {
    // Select 240 lines in Mode 4 with registers 0 and 1, then halt.
    let program = [
        0x3e, 0x06, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf, 0x3e, 0x48, 0xd3, 0xbf, 0x3e, 0x81, 0xd3,
        0xbf, 0x76,
    ];
    let mut session = boot(GG, &program, 1);
    let blank = |session: &mut SmsSession| {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Pcm::default(),
            effects: &mut Effects,
        };
        let control = RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
        match out.video {
            VideoOut::Software(frame) => {
                assert_eq!((frame.width, frame.height), (160, 144));
                assert!(frame.pixels.iter().all(|&byte| byte == 0));
                true
            }
            video => {
                assert_eq!(video, VideoOut::Duplicate);
                false
            }
        }
    };
    assert!(blank(&mut session), "after power-on");
    assert!(!blank(&mut session));
    let state = bytes(&mut session, StateContext::File);
    session
        .load_state(StateContext::File, StateSource::Bytes(&state))
        .unwrap();
    assert!(blank(&mut session), "after a load");
    assert!(!blank(&mut session));
}
