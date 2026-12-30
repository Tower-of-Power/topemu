// SPDX-License-Identifier: MPL-2.0
//! The session with small programs of our own in place of the system ROM.

use alloc::sync::Arc;

use top_core::{
    CdMedia, CdSector, CdTrack,
    cdi::{Config, DeviceClass, DiscSet, Launch, Pointer, PointerPort},
};
use top_host_api::{
    ControlError, DeviceInput, DevicePath, Parity, PointerInput,
    controls::{ControlKind, PointerRole, Surface},
    wire,
};
use top_time::civil::CivilTime;

use super::*;
use crate::{WriteAck, save_set::DetachReason};

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

const ROM: u32 = 0x0040_0000;
/// Display control register of channel 1, and bits of it: display on with
/// the control program of the retrace, wide lines, 60 Hz, interlace.
const DCR1: u32 = 0x004f_fff2;
const ON: u16 = 0xc200;
const SIXTY: u16 = 0x2000;
const INTERLACE: u16 = 0x1000;

fn halves(long: u32) -> [u16; 2] {
    let [a, b, c, d] = long.to_be_bytes();
    [u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]
}

/// What the caller wants first, then red at full level as the backdrop, then the display mode, then sleep.
fn program(mode: u16, first: &[u16]) -> Arc<[u8]> {
    let mut words = first.to_vec();
    // MOVE.L value, address: the control program of channel 1.
    for (value, at) in [(0xd800_000c_u32, 0x400_u32), (0, 0x404)] {
        words.push(0x23fc);
        for long in [value, at] {
            words.extend(halves(long));
        }
    }
    let [high, low] = halves(DCR1);
    words.extend([0x33fc, mode, high, low]);
    words.extend([0x4e72, 0x2700]); // STOP #$2700
    let mut rom = vec![0; 512 * 1024];
    rom[..4].copy_from_slice(&0x8000_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&(ROM + 8).to_be_bytes());
    for (cell, word) in rom[8..].chunks_exact_mut(2).zip(words) {
        cell.copy_from_slice(&word.to_be_bytes());
    }
    rom.into()
}

fn session(standard: CdiStandard, mode: u16) -> CdiSession {
    launched(standard, program(mode, &[]), 0)
}

/// The discs have one silent audio track, each of another length.
fn with_discs(standard: CdiStandard, mode: u16, count: u32) -> CdiSession {
    launched(standard, program(mode, &[]), count)
}

fn launched(standard: CdiStandard, rom: Arc<[u8]>, count: u32) -> CdiSession {
    let machine = Machine::new(Launch {
        config: Config { standard },
        system_rom: Some(rom),
        cartridge_rom: None,
        battery: None,
        now: CivilTime::Y2000,
        away: None,
        discs: DiscSet::new((0..count).map(audio_disc).collect()).unwrap_or_default(),
        pointers: [true, false],
    })
    .unwrap();
    CdiSession::boot(machine, NonZeroU64::MIN, SaveSet::new()).unwrap()
}

fn plain() -> CdiSession {
    session(CdiStandard::Hz50, ON)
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

struct Shown {
    size: [u32; 2],
    parity: Parity,
    complete: bool,
    pixels: Vec<u32>,
    sound: Frames,
}

fn run(session: &mut CdiSession) -> Shown {
    let mut sound = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAIN, &mut out);
    assert!(matches!(outcome, RunOutcome::FrameDone));
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    assert_eq!(frame.pitch, frame.width * 4);
    assert_eq!(frame.pixels.len(), (frame.pitch * frame.height) as usize);
    let field = frame.field.unwrap();
    let words = frame.pixels.chunks_exact(4);
    Shown {
        size: [frame.width, frame.height],
        parity: field.parity,
        complete: field.complete,
        pixels: words
            .map(|word| u32::from_ne_bytes(word.try_into().unwrap()))
            .collect(),
        sound,
    }
}

/// Runs until the picture format has settled.
fn settle(session: &mut CdiSession) {
    for _ in 0..4 {
        run(session);
    }
}

fn event(session: &mut CdiSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn pointer(port: u32, [x, y]: [i32; 2], actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(port),
        input: DeviceInput {
            actions,
            axes: [x, y, 0, 0, 0, 0, 0, 0],
        },
    }
}

fn over([x, y]: [u16; 2], buttons: u8) -> PointerInput {
    PointerInput {
        x,
        y,
        offscreen: false,
        buttons,
    }
}

fn gun(port: u32, input: PointerInput) -> HostEventKind {
    HostEventKind::Gun {
        port,
        secondary: false,
        input,
    }
}

fn held(session: &CdiSession) -> Pointer {
    *session.system().machine().board().pointer(PointerPort::One)
}

/// Position, pen and buttons of the absolute device in socket one.
fn sample(session: &CdiSession) -> ([u16; 2], bool, [bool; 2]) {
    let now = held(session);
    ([now.x, now.y], now.pen_down(), [now.button_1, now.button_2])
}

fn with_device(device: u32) -> CdiSession {
    let mut session = plain();
    session.set_device(0, device).unwrap();
    session
}

#[test]
fn a_field_has_a_picture_and_its_sound() {
    for (standard, mode, rows, samples) in [
        (CdiStandard::Hz50, ON, 280, 958..=959),
        (CdiStandard::Hz60, ON | SIXTY, 240, 799..=800),
    ] {
        let mut session = session(standard, mode);
        settle(&mut session);
        for _ in 0..2 {
            let from = session.system().cdi_audio_position();
            let shown = run(&mut session);
            assert!(shown.complete);
            assert_eq!(shown.parity, Parity::Progressive);
            assert_eq!(shown.size, [768, rows]);
            let info = session.av_info();
            assert_eq!([info.width, info.height], shown.size);
            assert_eq!([info.max_width, info.max_height], [768, 560]);
            // Level 230 of 16 to 235.
            assert!(shown.pixels.iter().all(|pixel| *pixel == 0x00f9_0000));
            assert_eq!(shown.sound.0, from);
            assert!(samples.contains(&shown.sound.1), "{}", shown.sound.1);
            assert_eq!(
                from + shown.sound.1 as u64,
                session.system().cdi_audio_position()
            );
            assert!(session.digests().is_some());
        }
    }
}

#[test]
fn an_interlaced_field_comes_alone_with_its_parity() {
    let mut session = session(CdiStandard::Hz50, ON | INTERLACE);
    settle(&mut session);
    let mut last = run(&mut session).parity;
    for _ in 0..4 {
        let shown = run(&mut session);
        assert!(shown.complete);
        assert_eq!(shown.size, [768, 280]);
        assert_ne!(shown.parity, last);
        assert_ne!(shown.parity, Parity::Progressive);
        last = shown.parity;
    }
}

#[test]
fn a_pointing_device_moves_and_holds_its_buttons() {
    assert_eq!(POINTER.validate(), Ok(()));
    let mut session = plain();
    run(&mut session);
    event(&mut session, pointer(0, [5, -3], 1)).unwrap();
    // Motion adds up until the player looks; buttons are levels.
    event(&mut session, pointer(0, [40_000, -4], 1 << 8)).unwrap();
    let now = held(&session);
    assert_eq!((now.dx, now.dy), (i16::MAX, -7));
    assert_eq!((now.button_1, now.button_2), (false, true));
    let path = DevicePath::port(0);
    let state = session.device_state(path).unwrap();
    assert_eq!((state.actions, state.axes), (1 << 8, [0; 8]));
    run(&mut session);
    run(&mut session);
    let now = held(&session);
    assert_eq!((now.dx, now.dy, now.button_2), (0, 0, true));
}

#[test]
fn an_event_that_does_not_fit_changes_nothing() {
    let mut session = plain();
    run(&mut session);
    let before = session.state_hash().unwrap();
    let cut = session.cut();
    let later = Time {
        edge: cut.edge + 1,
        ..cut
    };
    let past = Time {
        edge: cut.edge - 1,
        ..cut
    };
    let pad = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    for (kind, at, error) in [
        // The second socket is empty.
        (pointer(1, [1, 1], 0), cut, EventError::Unsupported),
        (pointer(2, [1, 1], 0), cut, EventError::Unsupported),
        (pointer(0, [1, 1], 1 << 1), cut, EventError::Refused),
        (pointer(0, [1, 1], 0), later, EventError::Refused),
        (pointer(0, [1, 1], 0), past, EventError::Past),
        (pad, cut, EventError::Unsupported),
    ] {
        let at = Some(at);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.state_hash().unwrap(), before);
    assert_eq!(session.device(0), Some(CDI_POINTER));
    assert_eq!(session.device(1), None);
    assert!(session.devices(1).is_empty());
    assert_eq!(session.set_device(0, CDI_POINTER), Ok(()));
    assert_eq!(
        session.set_device(1, CDI_POINTER),
        Err(ControlError::Invalid)
    );
}

#[test]
fn a_socket_takes_each_declared_device() {
    let path = DevicePath::port(0);
    let mut session = plain();
    let ids: Vec<u32> = session.devices(0).iter().map(|device| device.id).collect();
    assert_eq!(ids, [CDI_POINTER, CDI_TABLET, CDI_SCREEN]);
    for (device, controls, class) in [
        (CDI_TABLET, &TABLET, DeviceClass::Absolute),
        (CDI_SCREEN, &SCREEN, DeviceClass::AbsoluteScreen),
        (CDI_POINTER, &POINTER, DeviceClass::Relative),
    ] {
        assert_eq!(controls.validate(), Ok(()));
        event(&mut session, HostEventKind::Attach { path, device }).unwrap();
        assert_eq!(session.device(0), Some(device));
        assert_eq!(session.controls(path), Some(controls));
        assert_eq!(held(&session), Pointer::plugged(class));
        // The player asks the new device what it is.
        settle(&mut session);
        assert_eq!(held(&session).link.detected_class(), Some(class));
        // The device that is there already stays as it is.
        event(&mut session, pointer(0, [0, 0], 1 << 8)).unwrap();
        let before = session.state_hash().unwrap();
        session.set_device(0, device).unwrap();
        event(&mut session, HostEventKind::Attach { path, device }).unwrap();
        assert_eq!(session.state_hash().unwrap(), before);
    }
    for controls in [TABLET, SCREEN] {
        assert_eq!(
            controls.controls[0].kind,
            ControlKind::Pointer {
                index: 0,
                role: PointerRole::Position,
                surface: Surface::Own {
                    width: 1024,
                    height: 1024,
                },
            }
        );
    }

    let before = session.state_hash().unwrap();
    for (port, device) in [(0, 0), (0, 4), (1, CDI_TABLET), (2, CDI_TABLET)] {
        assert_eq!(session.set_device(port, device), Err(ControlError::Invalid));
        let path = DevicePath::port(port);
        assert_eq!(
            event(&mut session, HostEventKind::Attach { path, device }),
            Err(EventError::Unsupported)
        );
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn an_absolute_device_follows_the_host_pointer() {
    for device in [CDI_TABLET, CDI_SCREEN] {
        let mut session = with_device(device);
        for (to, at) in [
            ([0, 0], [0, 0]),
            ([1023, 0], [1023, 0]),
            ([0, 1023], [0, 1023]),
            ([511, 512], [511, 512]),
            // More than the device has.
            ([1024, 7], [1023, 7]),
            ([7, u16::MAX], [7, 1023]),
        ] {
            event(&mut session, gun(0, over(to, 0))).unwrap();
            assert_eq!(sample(&session), (at, true, [false; 2]));
        }
        // A device that stays where it is adds nothing to the state.
        let before = session.state_hash().unwrap();
        event(&mut session, gun(0, over([7, u16::MAX], 0))).unwrap();
        assert_eq!(session.state_hash().unwrap(), before);

        // Off the picture the last position stays, whatever the sample says.
        let away = PointerInput {
            offscreen: true,
            ..over([300, 300], 0)
        };
        for input in [away, PointerInput::default()] {
            event(&mut session, gun(0, input)).unwrap();
            assert_eq!(sample(&session), ([7, 1023], false, [false; 2]));
        }
        event(&mut session, gun(0, over([20, 30], 0))).unwrap();
        assert_eq!(sample(&session), ([20, 30], true, [false; 2]));
    }
}

#[test]
fn the_buttons_of_an_absolute_device_come_in_two_events() {
    let path = DevicePath::port(0);
    let second = |down: bool| pointer(0, [0, 0], u32::from(down) << 8);
    for device in [CDI_TABLET, CDI_SCREEN] {
        let mut session = with_device(device);
        // The first button and no other comes with the pointer.
        for (bits, down) in [(1, true), (0xfe, false), (0xff, true)] {
            event(&mut session, gun(0, over([40, 50], bits))).unwrap();
            assert_eq!(sample(&session), ([40, 50], true, [down, false]));
        }
        assert_eq!(session.device_state(path), Some(DeviceInput::default()));

        // Neither event changes what the other one brings.
        event(&mut session, second(true)).unwrap();
        assert_eq!(sample(&session), ([40, 50], true, [true, true]));
        assert_eq!(session.device_state(path).unwrap().actions, 1 << 8);
        event(&mut session, gun(0, over([41, 50], 0))).unwrap();
        assert_eq!(sample(&session), ([41, 50], true, [false, true]));
        event(&mut session, gun(0, PointerInput::default())).unwrap();
        assert_eq!(sample(&session), ([41, 50], false, [false, true]));
        event(&mut session, second(false)).unwrap();
        assert_eq!(sample(&session), ([41, 50], false, [false; 2]));
    }
}

#[test]
fn a_pointer_event_that_does_not_fit_changes_nothing() {
    let input = over([10, 10], 1);
    let refused = |session: &mut CdiSession, cases: &[(HostEventKind, EventError)]| {
        let before = session.state_hash().unwrap();
        for (kind, error) in cases {
            assert_eq!(event(session, kind.clone()), Err(*error), "{kind:?}");
        }
        assert_eq!(session.state_hash().unwrap(), before);
    };
    let mut session = plain();
    run(&mut session);
    refused(&mut session, &[(gun(0, input), EventError::Unsupported)]);

    session.set_device(0, CDI_TABLET).unwrap();
    let secondary = HostEventKind::Gun {
        port: 0,
        secondary: true,
        input,
    };
    let pad = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    refused(
        &mut session,
        &[
            (gun(1, input), EventError::Unsupported),
            (gun(2, input), EventError::Unsupported),
            (secondary, EventError::Unsupported),
            (pad, EventError::Unsupported),
            (pointer(0, [1, 0], 0), EventError::Refused),
            (pointer(0, [0, 0], 1), EventError::Refused),
        ],
    );
    let before = session.state_hash().unwrap();
    let cut = session.cut();
    for (edge, error) in [
        (cut.edge - 1, EventError::Past),
        (cut.edge + 1, EventError::Unsupported),
    ] {
        let at = Some(Time { edge, ..cut });
        let kind = gun(0, input);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn recorded_pointer_events_give_the_same_run() {
    const SAVED: usize = 9;
    let attach = |device| HostEventKind::Attach {
        path: DevicePath::port(0),
        device,
    };
    let script = |field: u16| match field {
        1 => vec![attach(CDI_TABLET)],
        11 => vec![attach(CDI_SCREEN), gun(0, over([1023, 0], 1))],
        5 | 14 => vec![gun(0, PointerInput::default())],
        6 | 15 => vec![pointer(0, [0, 0], 1 << 8)],
        0 | 18.. => vec![],
        _ => vec![gun(0, over([field * 90, 1023 - field * 9], 1))],
    };
    // The events go out as a movie keeps them.
    let mut session = plain();
    let mut movie = Vec::new();
    let mut results = Vec::new();
    let mut saved = Vec::new();
    for field in 0..20 {
        let mut bytes = Vec::new();
        for kind in script(field) {
            let at = Some(session.cut());
            let recorded = HostEvent { at, kind };
            wire::encode_event(&recorded, &mut bytes);
            session.push_event(recorded).unwrap();
        }
        movie.push(bytes);
        if movie.len() == SAVED {
            saved = session.save_bytes(StateContext::File).unwrap();
        }
        run(&mut session);
        results.push((session.state_hash().unwrap(), session.digests()));
    }
    assert_eq!(session.device(0), Some(CDI_SCREEN));

    let follow = |session: &mut CdiSession, from: usize| {
        for (field, (bytes, result)) in movie.iter().zip(&results).enumerate().skip(from) {
            let mut bytes = &bytes[..];
            while !bytes.is_empty() {
                let recorded = wire::decode_event(&mut bytes).unwrap();
                session.push_event(recorded).unwrap();
            }
            run(session);
            let now = (session.state_hash().unwrap(), session.digests());
            assert_eq!(now, *result, "field {field}");
        }
    };
    follow(&mut plain(), 0);

    // A state brings the device with it. The one here is still a mouse.
    let mut later = plain();
    later.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(later.device(0), Some(CDI_TABLET));
    assert_eq!(sample(&later), ([720, 951], true, [true, true]));
    run(&mut later);
    let now = (later.state_hash().unwrap(), later.digests());
    assert_eq!(now, results[SAVED - 1]);
    follow(&mut later, SAVED);
}

#[test]
fn a_new_device_reports_when_it_has_something_to_say() {
    let mut session = with_device(CDI_TABLET);
    settle(&mut session);
    event(&mut session, gun(0, over([5, 6], 1))).unwrap();
    settle(&mut session);
    session.set_device(0, CDI_POINTER).unwrap();
    settle(&mut session);
    // It has sent no more than a mouse that nobody has touched since the start.
    let mut untouched = plain();
    settle(&mut untouched);
    assert_eq!(held(&session), held(&untouched));
    event(&mut session, pointer(0, [1, 0], 0)).unwrap();
    assert_eq!(held(&session).dx, 1);
    settle(&mut session);
    assert_eq!(held(&session).dx, 0);
}

#[test]
fn a_reset_keeps_the_absolute_device_and_lets_go_of_it() {
    for (device, class) in [
        (CDI_TABLET, DeviceClass::Absolute),
        (CDI_SCREEN, DeviceClass::AbsoluteScreen),
    ] {
        let mut session = with_device(device);
        settle(&mut session);
        event(&mut session, gun(0, over([5, 6], 1))).unwrap();
        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(session.device(0), Some(device));
        assert_eq!(held(&session), Pointer::plugged(class));
    }
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = plain();
    settle(&mut session);
    event(&mut session, pointer(0, [9, 9], 1)).unwrap();
    let bytes = session.save_bytes(StateContext::File).unwrap();
    let first = run(&mut session);
    let (after, digests) = (session.state_hash().unwrap(), session.digests());
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none() && session.digests().is_none());
    let state = session.device_state(DevicePath::port(0)).unwrap();
    assert_eq!(state.actions, 1);
    let again = run(&mut session);
    assert_eq!(session.state_hash().unwrap(), after);
    assert_eq!(session.digests(), digests);
    assert!(again.pixels == first.pixels, "the picture");
    assert_eq!(
        (again.sound.0, again.sound.1),
        (first.sound.0, first.sound.1)
    );

    // A damaged file leaves the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    assert!(session.save_bytes(StateContext::Netplay).is_err());
    assert_eq!(session.state_hash().unwrap(), after);
}

#[test]
fn a_reset_switches_the_player_off_and_on() {
    let mut session = plain();
    let start = session.state_hash().unwrap();
    for kind in [ResetKind::Soft, ResetKind::PowerOn] {
        settle(&mut session);
        event(&mut session, pointer(0, [1, 1], 1)).unwrap();
        session.reset(kind).unwrap();
        assert_eq!(session.cut().edge, 0);
        assert!(session.retained_picture().is_none() && session.digests().is_none());
        assert_eq!(session.device(0), Some(CDI_POINTER));
        let state = session.device_state(DevicePath::port(0)).unwrap();
        assert_eq!(state, DeviceInput::default());
        // Less than a second went by, so the clock is where it was.
        assert_eq!(session.state_hash().unwrap(), start);
    }
}

fn audio_disc(number: u32) -> CdMedia {
    let end = 160 + number;
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    };
    let sector = CdSector {
        raw: [0; 2352],
        subcode: [0; 96],
    };
    let disc = CdMedia::new([track].into(), end)
        .unwrap()
        .with_sectors(vec![sector; end as usize].into())
        .unwrap();
    let digest = disc.media_digest();
    disc.with_fingerprint(digest)
}

#[test]
fn the_tray_takes_another_disc_only_when_it_is_open() {
    let mut session = with_discs(CdiStandard::Hz50, ON, 2);
    run(&mut session);
    let state = |session: &CdiSession| (session.ejected(), session.image_index());
    assert_eq!((session.image_count(), state(&session)), (2, (false, 0)));
    assert!(session.media().is_some());
    let index = HostEventKind::DiscIndex;
    assert_eq!(event(&mut session, index(0)), Ok(()));
    assert_eq!(event(&mut session, index(1)), Err(EventError::Refused));
    let change = [
        HostEventKind::DiscEjected(true),
        HostEventKind::DiscIndex(1),
        HostEventKind::DiscEjected(false),
    ];
    let before = session.save_bytes(StateContext::File).unwrap();
    for kind in change {
        event(&mut session, kind).unwrap();
    }
    assert_eq!(state(&session), (false, 1));
    let after = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &before).unwrap();
    assert_eq!(state(&session), (false, 0));
    session.load_bytes(StateContext::File, &after).unwrap();
    assert_eq!(state(&session), (false, 1));

    // The place after the last disc is the empty tray.
    assert_eq!(event(&mut session, index(3)), Err(EventError::Unsupported));
    assert_eq!(session.set_image_index(3), Err(ControlError::Invalid));
    session.set_ejected(true).unwrap();
    session.set_image_index(2).unwrap();
    assert_eq!(state(&session), (true, 2));
    run(&mut session);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(state(&session), (false, 0));
}

#[test]
fn a_player_without_a_disc_has_no_media_control() {
    let mut session = plain();
    assert!(session.media().is_none());
    for kind in [
        HostEventKind::DiscEjected(true),
        HostEventKind::DiscIndex(0),
    ] {
        assert_eq!(event(&mut session, kind), Err(EventError::Unsupported));
    }
}

/// Writes the battery RAM's file, if that is due.
fn offered(session: &mut CdiSession) -> Option<Arc<[u8]>> {
    let offer = session.saves().offer(NVRAM)?;
    session
        .saves()
        .acknowledge(NVRAM, offer.write, WriteAck::Complete);
    Some(offer.image)
}

#[test]
fn a_write_to_the_battery_ram_reaches_its_file_and_the_clock_does_not() {
    const CELL: u16 = 5;
    // MOVE.B #$5a, cell: a byte for a word.
    let store = [0x13fc, 0x005a, 0x0032, 2 * CELL];
    let mut session = launched(CdiStandard::Hz50, program(ON, &store), 0);
    assert_eq!(
        offered(&mut session),
        None,
        "a new battery RAM makes no file"
    );
    let before = session.save_bytes(StateContext::File).unwrap();

    // A prediction is never written.
    let mut quiet = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut quiet,
        effects: &mut NoEffects,
    };
    let ahead = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    assert_eq!(session.run_frame(ahead, &mut out), RunOutcome::FrameDone);
    assert_eq!(offered(&mut session), None);
    session
        .load_bytes(StateContext::SameInstance, &before)
        .unwrap();

    run(&mut session);
    let written = offered(&mut session).unwrap();
    assert_eq!(written.len(), 0x2000);
    assert_eq!(written[usize::from(CELL)], 0x5a);
    let after = session.save_bytes(StateContext::File).unwrap();

    // More than a second.
    for _ in 0..60 {
        run(&mut session);
    }
    let image = session.system.machine().board().battery().image();
    assert!(image[..] != written[..], "the clock runs");
    assert_eq!(offered(&mut session), None);

    // A state of another time of day leaves the file attached. One without
    // the write does not.
    session.load_bytes(StateContext::File, &after).unwrap();
    assert_eq!(session.saves().detached(NVRAM), None);
    run(&mut session);
    assert_eq!(offered(&mut session), None);
    session.load_bytes(StateContext::File, &before).unwrap();
    assert_eq!(session.saves().detached(NVRAM), Some(DetachReason::Loaded));
    run(&mut session);
    assert_eq!(offered(&mut session), None);
}

#[test]
fn a_date_that_the_program_sets_reaches_the_file_each_time() {
    const MINUTES: usize = 0x1ffa;
    // MOVE.B to the control cell, the minutes, and the control cell again.
    let set = [
        [0x13fc, 0x0080, 0x0032, 0x3ff0],
        [0x13fc, 0x0034, 0x0032, 0x3ff4],
        [0x13fc, 0x0000, 0x0032, 0x3ff0],
    ];
    let mut session = launched(CdiStandard::Hz50, program(ON, set.as_flattened()), 0);
    let start = session.save_bytes(StateContext::SameInstance).unwrap();
    run(&mut session);
    assert_eq!(offered(&mut session).unwrap()[MINUTES], 0x34);
    for _ in 0..60 {
        run(&mut session);
    }
    assert_eq!(offered(&mut session), None);

    // The program sets it again after the player was off, at other seconds.
    session.reset(ResetKind::PowerOn).unwrap();
    run(&mut session);
    assert_eq!(offered(&mut session).unwrap()[MINUTES], 0x34);

    // And after a step back to before that.
    session
        .load_bytes(StateContext::SameInstance, &start)
        .unwrap();
    assert_eq!(session.told.date_writes, None);
    run(&mut session);
    assert_eq!(offered(&mut session).unwrap()[MINUTES], 0x34);
    assert_eq!(session.saves().detached(NVRAM), None);
}
