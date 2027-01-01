// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::ops::Range;

use top_core::odyssey::{BoardRun, Card, LaunchError, VerticalLock};
use top_host_api::{ControlError, DebugError, PcmBatch, StepUnit, StopDetail};

use super::*;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const LINE: u64 = 10_238;
/// Fields until the position capacitors, empty at power on, have charged.
const SETTLED: usize = 120;
const GREY: u32 = 0x40_4040;
const WHITE: u32 = 0xff_ffff;

fn boot(card: Option<Card>, lock: VerticalLock) -> OdysseySession {
    let config = Config {
        links: card.map_or(Config::default().links, Card::links),
        lock,
        ..Config::default()
    };
    OdysseySession::boot(config, NonZeroU64::MIN).unwrap()
}

fn locked(card: Card) -> OdysseySession {
    boot(Some(card), VerticalLock::Locked)
}

const JACK: DevicePath = DevicePath::port(2);

fn rifle_config(card: Card) -> Config {
    Config {
        links: card.links(),
        rifle: true,
        ..Config::default()
    }
}

fn with_rifle(card: Card) -> OdysseySession {
    OdysseySession::boot(rifle_config(card), NonZeroU64::MIN).unwrap()
}

struct Silent;

impl top_host_api::AudioSink for Silent {
    fn push(&mut self, _: PcmBatch<'_>) {
        panic!("the console has no sound");
    }
}

impl top_host_api::EffectSink for Silent {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn frame(session: &mut OdysseySession) -> RunOutcome {
    session.run_frame(
        RETAIN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Silent,
            effects: &mut Silent,
        },
    )
}

fn run(session: &mut OdysseySession, fields: usize) {
    for _ in 0..fields {
        assert!(matches!(frame(session), RunOutcome::FrameDone));
    }
}

fn pixels(session: &OdysseySession) -> Vec<u32> {
    let frame = session.retained_picture().expect("a picture");
    assert_eq!((frame.width, frame.height), (640, 240));
    frame
        .pixels
        .chunks_exact(4)
        .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()))
        .collect()
}

/// Columns and rows between the outermost lit dots.
fn lit(session: &OdysseySession) -> (Range<usize>, Range<usize>) {
    let lit = pixels(session);
    let lit = lit
        .iter()
        .enumerate()
        .filter(|(_, pixel)| **pixel == WHITE)
        .map(|(at, _)| (at % 640, at / 640));
    let span = |along: &mut dyn Iterator<Item = usize>| {
        let first = along.next().expect("a lit dot");
        along.fold(first..first + 1, |span, at| {
            span.start.min(at)..span.end.max(at + 1)
        })
    };
    let columns = span(&mut lit.clone().map(|(x, _)| x));
    let rows = span(&mut lit.map(|(_, y)| y));
    (columns, rows)
}

fn push(
    session: &mut OdysseySession,
    path: DevicePath,
    actions: u32,
    levels: &[i32],
) -> Result<(), EventError> {
    let mut input = DeviceInput {
        actions,
        ..DeviceInput::default()
    };
    input.axes[..levels.len()].copy_from_slice(levels);
    session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Device { path, input },
    })
}

/// Run until an armed step ends and return its stop.
fn finish_step(session: &mut OdysseySession) -> StopReason {
    for _ in 0..2 {
        match frame(session) {
            RunOutcome::Stopped(stop) => return stop,
            RunOutcome::FrameDone => assert!(session.armed(), "the step was lost"),
        }
    }
    panic!("the step did not end")
}

#[test]
fn the_declarations_are_sound() {
    for controls in [&PLAYER_CONTROLS, &CONSOLE_CONTROLS, &RIFLE_CONTROLS] {
        assert_eq!(controls.validate(), Ok(()));
    }
    // Movies and settings files rely on every one of these.
    let shape = |controls: &top_host_api::DeviceControls| {
        controls
            .controls
            .iter()
            .map(|control| {
                use top_host_api::controls::{ControlKind, Hint, Rest};
                match control.kind {
                    ControlKind::Action { bit, .. } => (control.key, bit),
                    ControlKind::Absolute {
                        slot,
                        low: 0,
                        high: 0xffff,
                        rest,
                        ..
                    } => {
                        let light = control.hint == Hint::Light;
                        assert_eq!(rest == Rest::Springs(0), light);
                        (control.key, slot)
                    }
                    kind => panic!("{kind:?}"),
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(PLAYER_CONTROLS.key, "odyssey-control");
    assert_eq!(
        shape(&PLAYER_CONTROLS),
        [
            ("reset", 0),
            ("horizontal", 0),
            ("vertical", 1),
            ("english", 2)
        ]
    );
    assert_eq!(CONSOLE_CONTROLS.key, "odyssey-console");
    assert_eq!(shape(&CONSOLE_CONTROLS), [("speed", 0), ("center", 1)]);

    let mut session = locked(Card::Card1);
    for (path, controls) in [
        (DevicePath::port(0), Some(PLAYER_CONTROLS)),
        (DevicePath::port(1), Some(PLAYER_CONTROLS)),
        (DevicePath::port(2), None),
        (DevicePath::port(3), None),
        (DevicePath::CONSOLE, Some(CONSOLE_CONTROLS)),
    ] {
        assert_eq!(session.controls(path).copied(), controls, "{path:?}");
        assert_eq!(session.device_state(path).is_some(), controls.is_some());
    }
    assert_eq!(session.device(1), Some(PLAYER_UNIT));
    assert_eq!(session.device(2), None);
    assert_eq!(session.set_device(0, PLAYER_UNIT), Ok(()));
    assert_eq!(session.set_device(0, 0), Err(ControlError::Invalid));

    // The jack offers the rifle, and only a new start plugs it in.
    assert_eq!(RIFLE_CONTROLS.key, "odyssey-rifle");
    let expected = [("trigger", 0), ("pump", 1), ("light", 0)];
    assert_eq!(shape(&RIFLE_CONTROLS), expected);
    assert_eq!(session.devices(2)[0].id, RIFLE_UNIT);
    let refused = Err(ControlError::Invalid);
    assert_eq!(session.set_device(2, RIFLE_UNIT), refused);
    let session = with_rifle(Card::Card9);
    assert_eq!(session.device(2), Some(RIFLE_UNIT));
    assert_eq!(session.controls(JACK), Some(&RIFLE_CONTROLS));
}

#[test]
fn a_shot_at_a_bright_place_puts_the_target_out() {
    // The target is player 2 on card 9 and the ball on card 10.
    for (card, target) in [(Card::Card9, 1), (Card::Card10, 2)] {
        let mut session = with_rifle(card);
        run(&mut session, SETTLED);
        let mut dark = |actions, light| {
            push(&mut session, JACK, actions, &[light]).unwrap();
            frame(&mut session);
            signal_view(session.system().machine()).spots[target].dark
        };
        let (idle, trigger, pump) = (0, 1, 2);
        assert!(!dark(trigger, 0x4040), "the grey is no target");
        assert!(!dark(trigger, 65_535), "the trigger was held before");
        assert!(!dark(idle, 65_535), "light alone");
        assert!(dark(trigger, 65_535));
        assert!(dark(idle, 0));
        assert!(!dark(pump, 0));
        assert!(dark(pump | trigger, 65_535), "the pump is still back");
        assert!(dark(pump | trigger, 65_535));
        assert!(dark(idle, 0));
        assert!(!dark(pump, 0));
    }
}

#[test]
fn the_rifle_stays_as_it_is_held() {
    let mut session = with_rifle(Card::Card9);
    run(&mut session, 3);
    let latched = |session: &OdysseySession| session.system().machine().board().crowbar.latched;
    push(&mut session, JACK, 3, &[54_321]).unwrap();
    assert!(latched(&session));
    let held = session.device_state(JACK).unwrap();
    assert_eq!((held.actions, held.axes[0]), (3, 54_321));
    let bytes = session.save_bytes(StateContext::File).unwrap();
    push(&mut session, JACK, 2, &[0]).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert_eq!(session.device_state(JACK), Some(held));
    // The same hand on the same trigger is not another shot.
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.device_state(JACK), Some(held));
    assert!(!latched(&session));
    push(&mut session, JACK, 3, &[54_321]).unwrap();
    assert!(!latched(&session));

    // A console without the rifle takes neither its events nor its states.
    let mut without = locked(Card::Card9);
    let unsupported = Err(EventError::Unsupported);
    assert_eq!(push(&mut without, JACK, 1, &[54_321]), unsupported);
    assert!(without.load_bytes(StateContext::File, &bytes).is_err());
}

/// The front end averages the picture over 17 dots by 9 lines around the aim
/// (ADR-0065 step 7). In the middle of a target it must see white alone.
#[test]
fn a_target_is_larger_than_what_the_rifle_sees() {
    for run_of_board in [BoardRun::Blak1972Run1, BoardRun::BlakRun2, BoardRun::Bk12] {
        let config = Config {
            run: run_of_board,
            ..rifle_config(Card::Card9)
        };
        let mut session = OdysseySession::boot(config, NonZeroU64::MIN).unwrap();
        run(&mut session, SETTLED);
        let (columns, rows) = lit(&session);
        assert!(columns.len() > 2 * 17, "{run_of_board:?} {columns:?}");
        assert!(rows.len() > 2 * 9, "{run_of_board:?} {rows:?}");
    }
}

#[test]
fn every_level_comes_back_as_it_was_pushed() {
    let mut session = locked(Card::Card1);
    let values = [0, 1, 255, 256, 32_767, 32_769, 54_321, 65_534, 65_535];
    for (step, &first) in values.iter().enumerate() {
        let at = |ahead: usize| values[(step + ahead) % values.len()];
        // Another value on every control, so no two can be exchanged.
        let samples = [
            (DevicePath::port(0), 1, [first, at(1), at(2)]),
            (DevicePath::port(1), 0, [at(3), at(4), at(5)]),
            (DevicePath::CONSOLE, 0, [at(6), at(7), 0]),
        ];
        for (path, actions, levels) in &samples {
            push(&mut session, *path, *actions, levels).unwrap();
        }
        let held = |session: &OdysseySession| {
            for (path, actions, levels) in &samples {
                let state = session.device_state(*path).unwrap();
                assert_eq!((state.actions, &state.axes[..3]), (*actions, &levels[..]));
                assert_eq!(state.axes[3..], [0; 5]);
            }
        };
        held(&session);
        let bytes = session.save_bytes(StateContext::File).unwrap();
        for (path, ..) in &samples {
            push(&mut session, *path, 0, &[77, 78]).unwrap();
        }
        session.load_bytes(StateContext::File, &bytes).unwrap();
        held(&session);
        // The power switch does not turn a knob.
        session.reset(ResetKind::PowerOn).unwrap();
        held(&session);
    }
}

#[test]
fn a_refused_event_changes_nothing() {
    let mut session = locked(Card::Card1);
    run(&mut session, 2);
    let before = session.state_hash().unwrap();
    let refused = Err(EventError::Refused);
    let unsupported = Err(EventError::Unsupported);
    let one = DevicePath::port(0);
    assert_eq!(push(&mut session, one, 2, &[]), refused);
    assert_eq!(push(&mut session, one, 0, &[0, 0, 0, 1]), refused);
    assert_eq!(push(&mut session, one, 0, &[5, 65_536]), refused);
    assert_eq!(push(&mut session, one, 0, &[5, 5, -1]), refused);
    assert_eq!(
        push(&mut session, DevicePath::CONSOLE, 1, &[5, 5]),
        refused,
        "the console has no button"
    );
    assert_eq!(
        push(&mut session, DevicePath::port(2), 0, &[]),
        unsupported,
        "nothing is plugged into the jack"
    );
    let cut = session.cut();
    for (edge, expected) in [
        (cut.edge - 1, Err(EventError::Past)),
        (cut.edge + 1, refused),
    ] {
        let at = Some(Time { edge, ..cut });
        for kind in [
            HostEventKind::Device {
                path: one,
                input: DeviceInput::default(),
            },
            HostEventKind::Reset(ResetKind::PowerOn),
        ] {
            let is_reset = matches!(kind, HostEventKind::Reset(_));
            let expected = if is_reset { refused } else { expected };
            assert_eq!(session.push_event(HostEvent { at, kind }), expected);
        }
    }
    for kind in [
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
        HostEventKind::Reset(ResetKind::Soft),
    ] {
        assert_eq!(
            session.push_event(HostEvent { at: None, kind }),
            unsupported
        );
    }
    assert_eq!(session.state_hash().unwrap(), before);

    // The same sample stamped with the cut is taken, and changes nothing.
    let input = session.device_state(one).unwrap();
    let kind = HostEventKind::Device { path: one, input };
    let at = Some(cut);
    assert_eq!(session.push_event(HostEvent { at, kind }), Ok(()));
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn the_knobs_carry_the_spot_over_the_picture() {
    let mut session = locked(Card::Card2);
    let both = |session: &mut OdysseySession, levels: [i32; 2]| {
        for port in 0..2 {
            push(session, DevicePath::port(port), 0, &levels).unwrap();
        }
        run(session, SETTLED);
        lit(session)
    };
    let (left, top) = both(&mut session, [0, 0]);
    let (right, bottom) = both(&mut session, [65_535, 65_535]);
    // The whole travel of the knobs is inside the picture.
    for (near, far, size) in [(&left, &right, 640), (&top, &bottom, 240)] {
        assert!(near.start < size / 16, "{near:?}");
        assert!(far.start > size * 3 / 4 && far.end < size, "{far:?}");
        assert!(near.len().abs_diff(far.len()) <= 1, "{near:?} {far:?}");
    }
    // One knob moves one axis of one player.
    push(&mut session, DevicePath::port(0), 0, &[0, 65_535]).unwrap();
    run(&mut session, SETTLED);
    let (columns, rows) = lit(&session);
    assert_eq!(rows, bottom);
    assert_eq!((columns.start, columns.end), (left.start, right.end));
}

#[test]
fn the_console_knob_moves_the_wall() {
    let mut session = locked(Card::Card1);
    let mut wall = |center| {
        push(&mut session, DevicePath::CONSOLE, 0, &[0, center]).unwrap();
        run(&mut session, SETTLED);
        signal_view(session.system().machine()).spots[3].across[0]
    };
    assert!(wall(0) + 4_000 < wall(65_535));
}

#[test]
fn odyssey_reset_hands_ball_height_to_the_player_who_serves() {
    // Card sheet E.3. Put the players out of the way and give their ENGLISH
    // knobs different heights. The last server keeps control after release.
    let mut session = locked(Card::Card1);
    let one = DevicePath::port(0);
    let two = DevicePath::port(1);
    let high = [12_000, 65_535, 41_400];
    let low = [53_000, 65_535, 25_180];
    push(&mut session, one, 1, &high).unwrap();
    push(&mut session, two, 0, &low).unwrap();
    run(&mut session, 2 * SETTLED);
    push(&mut session, one, 0, &high).unwrap();
    run(&mut session, 1);
    let before = signal_view(session.system().machine());
    assert!(!before.latches.english_high);
    let saved = session.save_bytes(StateContext::File).unwrap();

    let serve = |session: &mut OdysseySession| {
        push(session, two, 1, &low).unwrap();
        run(session, 1);
        push(session, two, 0, &low).unwrap();
        run(session, SETTLED);
        let after = signal_view(session.system().machine());
        assert!(after.latches.english_high);
        assert!(after.spots[2].down[0] > before.spots[2].down[0]);
        (session.state_hash().unwrap(), session.digest(), after)
    };
    let result = serve(&mut session);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(serve(&mut session), result);
}

#[test]
fn the_reset_button_acts_while_it_is_held() {
    let mut session = locked(Card::Card4);
    let dark = |session: &mut OdysseySession, actions| {
        push(session, DevicePath::port(0), actions, &[0, 0]).unwrap();
        frame(session);
        signal_view(session.system().machine()).spots[1].dark
    };
    assert!(dark(&mut session, 1));
    assert!(!dark(&mut session, 0));
}

#[test]
fn a_frame_has_a_picture_and_no_sound() {
    let mut session = locked(Card::Card2);
    assert!(session.retained_picture().is_none() && session.digest().is_none());
    run(&mut session, SETTLED);
    let info = session.av_info();
    assert_eq!((info.width, info.height), (640, 240));
    assert_eq!(info.fps.denominator.get(), 262 * LINE);
    assert!(session.digest().is_some());
    let seen = pixels(&session);
    assert!(seen.iter().all(|pixel| [GREY, WHITE].contains(pixel)));
    assert!(seen.contains(&GREY) && seen.contains(&WHITE));

    // Without a card there is no power.
    let mut off = boot(None, VerticalLock::Free);
    run(&mut off, 3);
    assert!(off.digest().is_some());
    assert!(pixels(&off).iter().all(|pixel| *pixel == 0));
}

#[test]
fn a_line_step_runs_one_line() {
    let mut session = locked(Card::Card1);
    let mut plain = locked(Card::Card1);
    run(&mut session, 1);
    run(&mut plain, 2);
    for line in 0..262 {
        let id = session.step(StepUnit::Line).unwrap();
        assert!(session.armed());
        let stop = finish_step(&mut session);
        assert!(!session.armed() && !stop.step_pending);
        assert_eq!(session.cut().edge, (262 + line + 1) * LINE);
        assert_eq!(stop.cut, session.cut());
        assert_eq!(stop.field_finalized, line == 261);
        assert_eq!(
            (stop.stops[0].rule_id, stop.stops[0].detail),
            (id, StopDetail::Step(StepUnit::Line))
        );
        let view = session.odyssey_ext().unwrap().odyssey_signals().unwrap();
        assert_eq!(u64::from(view.line), line);
    }
    // A field in steps is the field in one run.
    assert_eq!(session.digest(), plain.digest());
    assert!(session.digest().is_some());
    assert_eq!(pixels(&session), pixels(&plain));
    assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn a_line_step_crosses_the_edge_of_a_free_field() {
    let mut session = boot(Some(Card::Card1), VerticalLock::Free);
    run(&mut session, 1);
    // The edge cuts line 262 after 2,303 ticks.
    assert_eq!(session.cut().edge, 262 * LINE + 2_303);
    for line in 263..=600 {
        session.step(StepUnit::Line).unwrap();
        finish_step(&mut session);
        assert_eq!(session.cut().edge, (line + 1) * LINE);
    }
    let mut plain = boot(Some(Card::Card1), VerticalLock::Free);
    run(&mut session, 1);
    run(&mut plain, 3);
    assert!(session.digest().is_some());
    assert_eq!(session.digest(), plain.digest());
}

#[test]
fn a_field_step_runs_one_field() {
    for (lock, field) in [
        (VerticalLock::Locked, 262 * LINE),
        (VerticalLock::Free, 2_684_659),
    ] {
        let mut session = boot(Some(Card::Card1), lock);
        for end in 1..=3 {
            session.step(StepUnit::Field).unwrap();
            let stop = finish_step(&mut session);
            assert!(stop.field_finalized);
            assert_eq!(stop.stops[0].detail, StopDetail::Step(StepUnit::Field));
            assert_eq!(session.cut().edge, end * field);
            assert!(session.digest().is_some());
        }
        // From inside a field it stops at the end of that field.
        session.step(StepUnit::Line).unwrap();
        finish_step(&mut session);
        session.step(StepUnit::Field).unwrap();
        finish_step(&mut session);
        assert_eq!(session.cut().edge, 4 * field);
        assert!(session.digest().is_some());
    }
}

#[test]
fn a_cancelled_step_does_not_stop_the_run() {
    let mut session = locked(Card::Card1);
    let id = session.step(StepUnit::Line).unwrap();
    assert_eq!(session.clear_rule(id + 1), Err(DebugError::UnknownRule));
    assert_eq!(session.clear_rule(id), Ok(()));
    run(&mut session, 1);
    session.step(StepUnit::Line).unwrap();
    assert_eq!(session.pause(), Ok(session.cut()));
    run(&mut session, 1);
    let instruction = StepUnit::Instruction {
        master: top_host_api::SourceId(0),
    };
    assert_eq!(session.step(instruction), Err(DebugError::Unsupported));
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = locked(Card::Card1);
    run(&mut session, 5);
    // In the middle of a field.
    session.step(StepUnit::Line).unwrap();
    finish_step(&mut session);
    let bytes = session.save_bytes(StateContext::File).unwrap();
    run(&mut session, 2);
    let (hash, digest) = (session.state_hash().unwrap(), session.digest());
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none() && session.digest().is_none());
    run(&mut session, 1);
    assert_eq!(session.digest(), None, "the field lacks its first line");
    run(&mut session, 1);
    assert_eq!(
        (session.state_hash().unwrap(), session.digest()),
        (hash, digest)
    );

    // A damaged state and one of another card leave the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    let mut other = locked(Card::Card2);
    let foreign = other.save_bytes(StateContext::File).unwrap();
    for bad in [&damaged, &foreign, &bytes[1..].to_vec()] {
        assert!(session.load_bytes(StateContext::File, bad).is_err());
    }
    assert!(other.load_bytes(StateContext::File, &bytes).is_err());
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn the_power_switch_starts_over() {
    let mut session = locked(Card::Card1);
    let new = session.state_hash().unwrap();
    run(&mut session, 3);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut().edge, 0);
    assert!(session.retained_picture().is_none() && session.digest().is_none());
    assert_eq!(session.state_hash().unwrap(), new);
    run(&mut session, 1);
}

#[test]
fn a_console_that_cannot_run_is_refused() {
    let refusal = |config| OdysseySession::boot(config, NonZeroU64::MIN).err();
    let run = BoardRun::Export50Hz;
    assert_eq!(
        refusal(Config {
            run,
            ..Config::default()
        }),
        Some(PowerOnError::Launch(LaunchError::RunNotCharacterised(run)))
    );
}

/// The state at a cut, and the picture that was shown there.
fn seen(session: &mut OdysseySession) -> (Time, top_state::StateHash, Vec<u32>) {
    let hash = session.state_hash().unwrap();
    (session.cut(), hash, pixels(session))
}

#[test]
fn going_back_gives_the_state_and_the_picture_of_each_field() {
    for lock in [VerticalLock::Locked, VerticalLock::Free] {
        let mut session = boot(Some(Card::Card2), lock);
        run(&mut session, SETTLED);
        assert!(session.configure_rewind(1 << 26, 30));
        let mut fields = Vec::new();
        for turn in 0..40 {
            let levels = [turn * 1_500, 65_535 - turn * 900, turn];
            push(&mut session, DevicePath::port(0), 0, &levels).unwrap();
            run(&mut session, 1);
            // Every second cut is packed, as the worker does.
            let capture = session.capture_rewind().unwrap().unwrap();
            if turn % 2 == 0 {
                assert!(session.accept_rewind(capture.compress().unwrap()));
            }
            assert!(session.capture_rewind().unwrap().is_none(), "kept twice");
            fields.push(seen(&mut session));
        }
        assert_ne!(fields[38].2, fields[39].2);
        assert_eq!(session.rewind_available(), 30);
        assert!(session.rewind(31).is_err());
        assert!(seen(&mut session) == fields[39], "a refusal changed it");
        for (fields_back, at) in [(1, 38), (3, 35), (20, 15)] {
            session.rewind(fields_back).unwrap();
            assert!(seen(&mut session) == fields[at], "field {at}");
            assert_eq!(session.digest(), None);
        }
        // The same knobs from there give the same fields.
        for turn in 16..20 {
            let levels = [turn * 1_500, 65_535 - turn * 900, turn];
            push(&mut session, DevicePath::port(0), 0, &levels).unwrap();
            run(&mut session, 1);
            session.capture_rewind().unwrap();
            let field = usize::try_from(turn).unwrap();
            assert!(seen(&mut session) == fields[field], "field {field}");
        }
        session.rewind(2).unwrap();
        assert!(seen(&mut session) == fields[17], "field 17");
    }
}

#[test]
fn going_back_from_inside_a_field_goes_to_its_start() {
    let mut session = locked(Card::Card1);
    assert!(session.configure_rewind(1 << 26, 30));
    run(&mut session, 3);
    session.capture_rewind().unwrap();
    let start = seen(&mut session);
    session.step(StepUnit::Line).unwrap();
    finish_step(&mut session);
    assert!(session.capture_rewind().unwrap().is_none(), "no field edge");
    session.step(StepUnit::Field).unwrap();
    session.rewind(1).unwrap();
    assert!(seen(&mut session) == start, "not the start of the field");
    assert!(!session.armed());
    run(&mut session, 1);
    assert!(session.digest().is_some(), "the field is whole again");
}

#[test]
fn another_timeline_has_another_history() {
    let mut session = locked(Card::Card1);
    let kept = |session: &mut OdysseySession| {
        run(session, 1);
        session.capture_rewind().unwrap();
        run(session, 1);
        session.capture_rewind().unwrap();
        assert_eq!(session.rewind_available(), 1);
    };
    assert_eq!(session.rewind(1), Err(StateError::Unsupported));
    assert!(!session.configure_rewind(64, 30), "no room for one cut");
    assert!(session.configure_rewind(1 << 26, 30));
    kept(&mut session);
    let state = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.rewind_available(), 0);
    kept(&mut session);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.rewind_available(), 0);
    kept(&mut session);
    session.disable_rewind();
    assert_eq!(session.rewind_storage(), (0, 0, false));
}

#[test]
fn the_launch_options_are_those_of_the_console() {
    use top_core::odyssey::BoardRun;
    let schema = odyssey_option_schema();
    let stock = boot(None, VerticalLock::Locked);
    for option in &schema {
        assert_eq!(stock.value(&option.key), Some(option.default.as_str()));
        for value in &option.values {
            let mut config = Config::default();
            assert!(odyssey_select(&mut config, &option.key, &value.key));
            let session = OdysseySession::boot(config, NonZeroU64::MIN).unwrap();
            assert_eq!(session.value(&option.key), Some(value.key.as_str()));
        }
    }
    let mut config = Config::default();
    assert!(!odyssey_select(&mut config, ODYSSEY_RUN_KEY, "export"));
    assert!(!odyssey_select(&mut config, "odyssey_rifle", "on"));
    assert_eq!(config.run, BoardRun::BlakRun2);
}
