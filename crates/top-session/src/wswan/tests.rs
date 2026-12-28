// SPDX-License-Identifier: MPL-2.0
//! Synthetic V30MZ programs. No firmware or external cartridge is needed.

use alloc::vec::Vec;

use top_host_api::{
    DeviceInput, Effect, EffectSink, IconRow, PcmBatch,
    clock::{CivilTime, ClockNotice, ClockValue, HostInstant},
};

use super::*;
use crate::save_set::DetachReason;

const UTC: u64 = 1_709_211_909;

fn host(utc: u64) -> ClockChoice {
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: 3600,
    })
}

fn cart(save: u8, clock: bool, code: &[u8]) -> Cartridge {
    let mut image = vec![0; 0x1_0000];
    image[..code.len()].copy_from_slice(code);
    image[code.len()] = 0xf4; // HLT
    let footer = &mut image[0xfff0..];
    footer[..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]); // JMP F000:0000
    footer[11] = save;
    footer[12] = 4;
    footer[13] = u8::from(clock);
    Cartridge::from_rom(image.into()).unwrap()
}

fn boot(cartridge: Cartridge, images: Images<'_>, choice: ClockChoice) -> WswanSession {
    WswanSession::boot(
        Model::Sphinx,
        cartridge,
        None,
        images,
        choice,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Sound {
    first: Option<u64>,
    samples: Vec<[i16; 2]>,
}

impl AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(batch.first, first + self.samples.len() as u64);
        self.samples.extend_from_slice(batch.frames);
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {}
}

fn run(session: &mut WswanSession, phase: ExecutionPhase) -> Sound {
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        audio: &mut sound,
        effects: &mut Effects,
        video: VideoOut::None,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(frame) = out.video else {
        panic!("one software picture");
    };
    assert_eq!((frame.width, frame.height, frame.pitch), (224, 144, 896));
    assert!(!sound.samples.is_empty());
    sound
}

fn file(session: &WswanSession) -> Vec<u8> {
    session.save_bytes(StateContext::File).unwrap()
}

fn push(session: &mut WswanSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn adjust(session: &mut WswanSession, act: ClockAct) {
    push(
        session,
        HostEventKind::Clock {
            path: DevicePath::CONSOLE,
            act,
        },
    )
    .unwrap();
}

fn date(session: &WswanSession) -> u64 {
    let ClockValue::Date(Some(value)) = session.clock_reading().unwrap().value else {
        panic!("a valid date");
    };
    value.seconds()
}

#[test]
fn wswan_joins_short_fields_and_replays_the_same_samples() {
    // MOV AL,0 / OUT 16h,AL selects one line per field.
    let mut session = boot(
        cart(0, false, &[0xb0, 0, 0xe6, 0x16]),
        Images::default(),
        host(UTC),
    );
    assert_eq!(session.av_info().fps, ratio(4000, 53));
    let first = run(&mut session, ExecutionPhase::Retained);
    assert_eq!(first.first, Some(0));
    assert_eq!(session.cut().edge, 80 * 1024);
    let state = file(&session);
    let next = run(&mut session, ExecutionPhase::Retained);
    assert_eq!(next.first, Some(first.samples.len() as u64));
    assert_eq!(session.cut().edge, FIELD_TICKS);
    let expected = file(&session);
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(run(&mut session, ExecutionPhase::Retained), next);
    assert_eq!(file(&session), expected);
}

#[test]
fn wswan_devices_and_clock_survive_a_file_but_not_a_wrong_cartridge() {
    let mut session = boot(cart(0x10, true, &[]), Images::default(), host(UTC));
    let device = |path, actions| HostEventKind::Device {
        path,
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    };
    let pad = DevicePath::port(0);
    let keys = (1 << 19) | (1 << 4) | (1 << 8);
    for at in [Time::ngp(1), Time::md(0)] {
        let event = HostEvent {
            at: Some(at),
            kind: device(pad, keys),
        };
        assert_eq!(session.push_event(event), Err(EventError::Refused));
        assert_eq!(session.device_state(pad).unwrap().actions, 0);
    }
    push(&mut session, device(pad, keys)).unwrap();
    assert_eq!(push(&mut session, device(pad, 2)), Err(EventError::Refused));
    push(&mut session, device(DevicePath::CONSOLE, 1)).unwrap();
    adjust(&mut session, ClockAct::Advance(86400));
    run(&mut session, ExecutionPhase::Retained);
    let saved = file(&session);
    let mut other = boot(cart(0x10, true, &[]), Images::default(), host(UTC + 10));
    other
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .unwrap();
    assert_eq!(other.device_state(pad).unwrap().actions, keys);
    assert_eq!(date(&other), UTC + 3600 + 86400);
    assert_eq!(other.saves.detached(CARTRIDGE), Some(DetachReason::Loaded));
    // A held Sound button is not a second press after a load.
    push(&mut other, device(DevicePath::CONSOLE, 1)).unwrap();
    assert_eq!(file(&other), saved);
    let mut wrong = boot(cart(0x10, true, &[0x90]), Images::default(), host(UTC));
    let before = file(&wrong);
    assert!(wrong.load_bytes(StateContext::File, &saved).is_err());
    assert_eq!(file(&wrong), before);
    assert!(wrong.saves.detached(CARTRIDGE).is_none());
}

#[test]
fn wswan_retained_sram_and_eeprom_writes_exclude_prediction() {
    // MOV AX,1000h / MOV DS,AX / MOV BYTE [3],5Ah.
    let ram = [0xb8, 0, 0x10, 0x8e, 0xd8, 0xc6, 6, 3, 0, 0x5a];
    // Enable writes, then write word 1 through C4..C8.
    let serial: Vec<_> = [
        (0xc6, 0x30),
        (0xc7, 1),
        (0xc8, 0x40),
        (0xc4, 0x34),
        (0xc5, 0x5a),
        (0xc6, 0x41),
        (0xc8, 0x20),
    ]
    .into_iter()
    .flat_map(|(port, value)| [0xb0, value, 0xe6, port])
    .collect();
    for (save, program, size) in [(2, ram.as_slice(), 32768), (0x10, serial.as_slice(), 128)] {
        let mut session = boot(cart(save, false, program), Images::default(), host(UTC));
        let before = file(&session);
        run(&mut session, ExecutionPhase::Speculative);
        assert_eq!(session.cartridge_save()[3], 0x5a);
        assert!(session.saves.waiting().next().is_none());
        session
            .load_bytes(StateContext::SameInstance, &before)
            .unwrap();
        run(&mut session, ExecutionPhase::Retained);
        let offered = session.saves.offer(CARTRIDGE).unwrap();
        assert_eq!(offered.image.len(), size);
        assert_eq!(offered.image[3], 0x5a);
        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(session.cartridge_save(), &*offered.image);
        session.load_bytes(StateContext::File, &before).unwrap();
        assert_eq!(
            session.saves.detached(CARTRIDGE),
            Some(DetachReason::Loaded)
        );
        assert_eq!(session.cartridge_save()[3], 0);
    }
}

#[test]
fn wswan_clock_keeps_its_phase_and_uses_only_the_resolved_time_away() {
    let mut session = boot(cart(0, true, &[]), Images::default(), host(UTC));
    assert_eq!(date(&session), UTC + 3600);
    let fresh = session.system.machine().board.cartridge.rtc.clock.unwrap();
    assert_eq!((fresh.status(), fresh.int_register()), (0, 0));
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.saves.waiting().next().is_none());
    let phase = session
        .system
        .machine()
        .board
        .cartridge
        .rtc
        .clock
        .unwrap()
        .phase();
    let bytes = session.save_clock(UTC + 200).unwrap();
    let images = Images {
        clock: Some(&bytes),
        ..Images::default()
    };
    let resumed = boot(cart(0, true, &[]), images, host(UTC + 210));
    assert_eq!(date(&resumed), UTC + 3600 + 210);
    assert_eq!(
        resumed
            .system
            .machine()
            .board
            .cartridge
            .rtc
            .clock
            .unwrap()
            .phase(),
        phase
    );
    let fixed = ClockChoice::Fixed(CivilTime::Y2000);
    let mut frozen = boot(cart(0, true, &[]), images, fixed);
    assert_eq!(date(&frozen), CivilTime::Y2000.seconds());
    assert!(
        frozen
            .integrity()
            .options
            .contains(&(CLOCK_KEY.into(), "fixed".into()))
    );
    assert!(frozen.save_clock(UTC).is_none());
    let no_stamp = Images {
        clock: Some(&bytes[..bytes.len() - 8]),
        ..images
    };
    let legacy = boot(cart(0, true, &[]), no_stamp, host(UTC + 210));
    assert_eq!(date(&legacy), UTC + 3600);
    assert_eq!(
        legacy.clock_reading().unwrap().origin.unwrap().notice,
        Some(ClockNotice::NoStamp)
    );
    adjust(&mut session, ClockAct::Set(CivilTime::Y2000));
    session.follow_clock(UTC + 205);
    adjust(&mut session, ClockAct::Advance(10));
    assert!(session.saves.offer(CARTRIDGE).is_some());
    let changed = session.save_clock(UTC + 209).unwrap();
    let images = Images {
        clock: Some(&changed),
        ..images
    };
    let resumed = boot(cart(0, true, &[]), images, host(UTC + 215));
    assert_eq!(date(&resumed), CivilTime::Y2000.seconds() + 20);
}

#[test]
fn wswan_clock_file_keeps_guest_registers_but_drops_a_partial_transfer() {
    // Set 24-hour mode and wait for the byte to finish. Start an alarm
    // write and halt before sending its second byte.
    let mut code = vec![0xb0, 0x40, 0xe6, 0xcb, 0xb0, 0x12, 0xe6, 0xca];
    code.extend_from_slice(&[0x90; 160]); // NOP
    code.extend_from_slice(&[0xb0, 0x08, 0xe6, 0xcb, 0xb0, 0x18, 0xe6, 0xca]);
    let board = || cart(0, true, &code);
    let chip = |session: &WswanSession| session.system.machine().board.cartridge.rtc.clock.unwrap();
    let mut session = boot(board(), Images::default(), host(UTC));
    let before = file(&session);
    run(&mut session, ExecutionPhase::Retained);
    let partial = chip(&session);
    assert_eq!(partial.status() & 0x40, 0x40);
    let state = file(&session);
    let mut restored = boot(board(), Images::default(), host(UTC));
    restored.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(chip(&restored), partial);

    // The pending write still belongs to the old timeline after a load.
    session.load_bytes(StateContext::File, &before).unwrap();
    assert_eq!(
        session.saves.detached(CARTRIDGE),
        Some(DetachReason::Loaded)
    );
    assert!(session.saves.offer(CARTRIDGE).unwrap().image.is_empty());
    let saved = session.save_clock(UTC).unwrap();
    let images = Images {
        clock: Some(&saved),
        ..Images::default()
    };
    let fresh = boot(board(), images, host(UTC));
    assert_ne!(chip(&fresh), partial);
    let mut idle = partial;
    idle.set_pins(false, true, true);
    assert_eq!(chip(&fresh), idle);
}

#[test]
fn wswan_wrong_size_or_malformed_battery_is_refused() {
    let wrong = [0; 127];
    for images in [
        Images {
            cartridge: Some(&wrong),
            ..Images::default()
        },
        Images {
            eeprom: Some(&wrong),
            ..Images::default()
        },
        Images {
            clock: Some(&wrong),
            ..Images::default()
        },
    ] {
        let result = WswanSession::boot(
            Model::Aswan,
            cart(0x10, true, &[]),
            None,
            images,
            host(UTC),
            NonZeroU64::MIN,
        );
        assert!(result.is_err());
    }
}

fn option(key: &str, value: &str) -> HostEventKind {
    HostEventKind::Option {
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn wswan_pause_before_the_first_field_leaves_the_next_step_free_to_turn() {
    for request in [PauseHandle::request, PauseHandle::request_field_boundary] {
        let mut session = boot(
            cart(0, false, &[0xb0, 2, 0xe6, 0x15]),
            Images::default(),
            host(UTC),
        );
        let start = session.cut();
        // Admit the queued command before run_frame can see its wake-up flag.
        request(&session.pause_handle());
        assert_eq!(session.probe().unwrap().pause().unwrap(), start);
        assert_eq!(session.cut(), start);
        assert_eq!(session.orientation(), Orientation::Horizontal);
        run(&mut session, ExecutionPhase::Retained);
        assert!(session.cut().edge > start.edge);
        assert_eq!(session.orientation(), Orientation::Vertical);
    }
}

#[test]
fn wswan_turn_is_live_but_never_changes_the_scan_state_or_action_bits() {
    use top_host_api::{
        ScreenOrientation::{Dynamic, Fixed},
        ScreenRotation::{R0, R90},
    };

    // Sleep, vertical, small and large circles.
    let mut session = boot(
        cart(0, false, &[0xb0, 0x2b, 0xe6, 0x15]),
        Images::default(),
        host(UTC),
    );
    let initial = file(&session);
    let start = session.machine_status().unwrap();
    assert_eq!(start.orientation, Some(Dynamic(R0)));
    assert_eq!(session.orientation(), Orientation::Horizontal);
    run(&mut session, ExecutionPhase::Retained);
    let panel = session.wswan_panel().unwrap();
    assert!(panel.sleep && panel.vertical && !panel.horizontal);
    assert_eq!(panel.circles, 5);
    assert_eq!(panel.orientation, Orientation::Vertical);
    let pixels = session.retained_picture().pixels.to_vec();
    let before = file(&session);
    let hash = session.state_hash().unwrap();
    let status = session.machine_status().unwrap();
    assert_eq!(session.machine_status(), Some(status));
    assert_eq!(status.orientation, Some(Dynamic(R90)));
    assert_eq!(status.icons.sleep, Some(true));
    assert_eq!(status.icons.horizontal, Some(false));
    assert_eq!(status.icons.vertical, Some(true));
    assert_eq!(status.icons.user, IconRow::new(0b111, 0b101));
    assert_eq!(status.icons.drive_access, None);
    let path = DevicePath::port(0);
    assert_eq!(session.controls(path), Some(&devices::PAD));
    assert_eq!(session.binding_hints(path), Some(&devices::VERTICAL));
    push(&mut session, option(ORIENTATION_KEY, "horizontal")).unwrap();
    assert_eq!(session.orientation(), Orientation::Horizontal);
    let forced = session.machine_status().unwrap();
    assert_eq!(forced.orientation, Some(Fixed(R0)));
    assert_eq!(forced.icons, status.icons);
    assert!(session.panel().vertical);
    assert_eq!(session.binding_hints(path), None);
    assert_eq!(session.retained_picture().pixels, pixels);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(file(&session), before);

    // Replayed events carry the printed key, independent of host mapping.
    for grip in ["vertical", "horizontal", "auto"] {
        push(&mut session, option(ORIENTATION_KEY, grip)).unwrap();
        let input = DeviceInput {
            actions: (1 << 4) | (1 << 19),
            ..DeviceInput::default()
        };
        push(&mut session, HostEventKind::Device { path, input }).unwrap();
        assert_eq!(session.device_state(path), Some(input));
        assert_eq!(session.value(ORIENTATION_KEY), Some(grip));
    }
    session.load_bytes(StateContext::File, &initial).unwrap();
    assert_eq!(session.machine_status(), Some(start));
    assert_eq!(session.orientation(), Orientation::Horizontal);
    assert!(!session.panel().sleep);
    session.load_bytes(StateContext::File, &before).unwrap();
    assert_eq!(session.machine_status(), Some(status));
    assert_eq!(session.panel(), panel);
}

#[test]
fn wswan_output_switch_changes_samples_and_restores_the_jack_and_volume_icons() {
    use top_host_api::wswan::Output;

    // Channel 2 voice only on the left. Enable both physical outputs.
    let code = [
        0xb0, 0x40, 0xe6, 0x89, 0xb0, 4, 0xe6, 0x94, 0xb0, 0x22, 0xe6, 0x90, 0xb0, 9, 0xe6, 0x91,
    ];
    let mut session = boot(cart(0, false, &code), Images::default(), host(UTC));
    assert_eq!(session.value(OUTPUT_KEY), Some("headphones"));
    let stereo = run(&mut session, ExecutionPhase::Retained);
    assert_eq!(stereo.samples.last(), Some(&[2048, 0]));
    let headphones = file(&session);
    let at = session.cut();
    push(&mut session, option(OUTPUT_KEY, "speaker")).unwrap();
    assert_eq!(session.cut(), at);
    assert_eq!(session.system.machine().board.peek_port(0x91), 9);
    assert_eq!(session.panel().output, Output::Speaker);
    let mono = run(&mut session, ExecutionPhase::Retained);
    assert_eq!(mono.samples.last(), Some(&[8192, 8192]));
    let sound = HostEventKind::Device {
        path: DevicePath::CONSOLE,
        input: DeviceInput {
            actions: 1,
            ..DeviceInput::default()
        },
    };
    push(&mut session, sound.clone()).unwrap();
    let panel = session.panel();
    assert!(panel.speaker && !panel.headphones);
    assert_eq!((panel.volume, panel.volume_segments), (2, 1));
    let status = session.machine_status().unwrap();
    assert_eq!(status.volume, Some(2));
    assert_eq!(status.icons.volume_segments, IconRow::new(3, 1));
    assert_eq!(status.icons.headphones, Some(false));
    assert_eq!(status.icons.speaker, Some(true));
    push(&mut session, sound).unwrap();
    assert_eq!(session.panel(), panel);
    let speaker = file(&session);
    push(&mut session, option(OUTPUT_KEY, "headphones")).unwrap();
    assert!(session.panel().headphones && !session.panel().speaker);
    session.load_bytes(StateContext::File, &speaker).unwrap();
    assert_eq!(session.machine_status(), Some(status));
    assert_eq!(session.panel(), panel);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.value(OUTPUT_KEY), Some("speaker"));
    session.load_bytes(StateContext::File, &headphones).unwrap();
    assert_eq!(session.value(OUTPUT_KEY), Some("headphones"));
    assert_eq!(session.system.machine().board.peek_port(0x91), 0x89);
    assert!(!session.panel().headphones && !session.panel().speaker);
}

#[test]
fn wswan_refused_options_preserve_both_machine_and_presentation() {
    let mut session = boot(cart(0, false, &[]), Images::default(), host(UTC));
    let before = file(&session);
    let panel = session.panel();
    for key in [ORIENTATION_KEY, OUTPUT_KEY, MODEL_KEY] {
        assert_eq!(
            push(&mut session, option(key, "unknown")),
            Err(EventError::Unsupported)
        );
    }
    for kind in [
        option(ORIENTATION_KEY, "vertical"),
        option(OUTPUT_KEY, "speaker"),
    ] {
        let event = HostEvent {
            at: Some(Time::ngp(1)),
            kind,
        };
        assert_eq!(session.push_event(event), Err(EventError::Refused));
    }
    assert_eq!(session.panel(), panel);
    assert_eq!(file(&session), before);
}
