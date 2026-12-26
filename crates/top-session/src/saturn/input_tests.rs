// SPDX-License-Identifier: MPL-2.0
//! The no-disc session with a small SH-2 program of our own.

use super::*;
use top_core::saturn::{Area, FirmwareError, FirmwareGroup, Launch, Profile};
use top_host_api::{
    ControlError, DeviceInput, DevicePath, EventError, HostEvent, HostEventKind, PortSet,
    controls::{ControlKind, Hint},
    wire,
};
use top_time::civil::CivilTime;

const START: Start = Start {
    now: CivilTime::Y2000,
    away: None,
    kept: None,
};
const FIRST: DevicePath = DevicePath::port(0);
const SECOND: DevicePath = DevicePath::port(1);
const CONSOLE: DevicePath = DevicePath::CONSOLE;

/// Select Start/A/C/B once, then keep copying PDR1 to the first byte
/// of backup RAM. There are no port writes in the polling loop.
fn session(area: Area) -> SaturnSession {
    let mut image = vec![0; 512 * 1024];
    image[..4].copy_from_slice(&0x400_u32.to_be_bytes());
    image[4..8].copy_from_slice(&0x0600_2000_u32.to_be_bytes());
    let code: [u16; 14] = [
        0xD107, 0xD208, 0xD308, 0xD409, // load PDR1, DDR1, IOSEL and backup addresses
        0xE060, 0x2200, // mov #$60,r0 / mov.b r0,@r2
        0xE040, 0x2100, // mov #$40,r0 / mov.b r0,@r1
        0xE001, 0x2300, // mov #1,r0 / mov.b r0,@r3
        0x6010, 0x2400, // mov.b @r1,r0 / mov.b r0,@r4
        0xAFFC, 0x0009, // bra back to the read / nop
    ];
    for (bytes, word) in image[0x400..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let addresses = [0x2010_0075_u32, 0x2010_0079, 0x2010_007D, 0x2018_0001];
    for (bytes, address) in image[0x420..].chunks_exact_mut(4).zip(addresses) {
        bytes.copy_from_slice(&address.to_be_bytes());
    }
    let launch = Launch {
        profile: Profile { area },
        boot_rom: &image,
        start: START,
        backup: None,
    };
    SaturnSession::new(Saturn::power_on(launch, NonZeroU64::MIN).unwrap())
}

fn sample(path: DevicePath, actions: u32) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path,
            input: DeviceInput {
                actions,
                ..DeviceInput::default()
            },
        },
    }
}

fn hash(session: &mut SaturnSession) -> top_state::StateHash {
    let (mut scratch, mut cache) = session.system.hash_tools();
    session.system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn session_boot_requires_the_selected_models_firmware() {
    let absent = SaturnSession::boot(Model::Victor, None, START, None, NonZeroU64::MIN);
    assert_eq!(
        absent.err(),
        Some(PowerOnError::Firmware(FirmwareError::Missing(
            FirmwareGroup::VSaturn
        )))
    );
}

#[test]
fn both_ports_map_each_host_action_to_its_physical_switch() {
    let mut session = session(Area::Japan);
    PAD_CONTROLS.validate().unwrap();
    CONSOLE_CONTROLS.validate().unwrap();
    assert_eq!(session.controls(CONSOLE), Some(&CONSOLE_CONTROLS));
    assert_eq!(session.controls(FIRST), Some(&PAD_CONTROLS));
    assert_eq!(session.controls(SECOND), Some(&PAD_CONTROLS));
    assert_eq!(session.devices(0), session.devices(1));
    assert_eq!(session.devices(1)[0].id, DIGITAL_PAD);
    assert!(session.devices(2).is_empty());
    assert_eq!(session.set_device(1, DIGITAL_PAD), Ok(()));
    assert_eq!(session.set_device(1, 0), Err(ControlError::Invalid));
    assert_eq!(
        session.set_device(2, DIGITAL_PAD),
        Err(ControlError::Invalid)
    );

    // Host action bits in SMPC report order, bit 15 down to bit 3.
    let keys = [
        ("right", 7),
        ("left", 6),
        ("down", 5),
        ("up", 4),
        ("start", 3),
        ("a", 1),
        ("c", 8),
        ("b", 0),
        ("r", 13),
        ("x", 10),
        ("y", 9),
        ("z", 11),
        ("l", 12),
    ];
    assert_eq!(PAD_CONTROLS.controls.len(), keys.len());
    for (index, (key, bit)) in keys.into_iter().enumerate() {
        let control = PAD_CONTROLS.controls.iter().find(|c| c.key == key).unwrap();
        assert_eq!(control.hint, Hint::Pad(bit), "{key}");
        assert_eq!(
            control.kind,
            ControlKind::Action {
                bit,
                latching: false
            }
        );
        for (port, path) in [FIRST, SECOND].into_iter().enumerate() {
            let event = sample(path, 1 << bit);
            session.accept_event(&event).unwrap();
            session.accept_event(&event).unwrap();
            assert_eq!(session.system.machine().pad(port), Some(0x8000 >> index));
            assert_eq!(session.system.machine().pad(1 - port), Some(0));
            assert_eq!(session.device_state(path).unwrap().actions, 1 << bit);
            session.accept_event(&sample(path, 0)).unwrap();
        }
    }
    // Both axes oppose themselves. Only B can close.
    session.accept_event(&sample(SECOND, 0xF1)).unwrap();
    assert_eq!(session.device_state(SECOND).unwrap().actions, 1);
    assert_eq!(session.cut(), Time::saturn(0));
}

#[test]
fn refused_samples_leave_the_cut_switches_and_history_unchanged() {
    use EventError::{Past, Refused, Unsupported};

    let mut session = session(Area::Japan);
    assert!(session.run_field(0).unwrap().is_some());
    session.accept_event(&sample(FIRST, 1)).unwrap();
    let cut = session.cut();
    let before = hash(&mut session);
    let history = session.system.history_stamp();
    let at = |time| HostEvent {
        at: Some(time),
        ..sample(FIRST, 0)
    };
    let socket = |sockets| DevicePath { port: 0, sockets };
    let axis = HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path: FIRST,
            input: DeviceInput {
                actions: 0,
                axes: [1; 8],
            },
        },
    };
    let legacy = HostEvent {
        at: None,
        kind: HostEventKind::Pad {
            port: 0,
            buttons: 0,
        },
    };
    for (event, reason) in [
        (at(Time::saturn(cut.edge - 1)), Past),
        (at(Time::saturn(cut.edge + 1)), Refused),
        (at(Time::pippin(cut.edge)), Refused),
        (sample(socket([0, 1, 0]), 0), Refused),
        (sample(socket([1, 0, 0]), 0), Unsupported),
        (sample(DevicePath::port(2), 0), Unsupported),
        (sample(CONSOLE, 1), Refused),
        (sample(FIRST, 1 << 2), Refused),
        (sample(SECOND, 1 << 16), Refused),
        (axis, Refused),
        (legacy, Unsupported),
    ] {
        assert_eq!(session.accept_event(&event), Err(reason));
    }
    assert_eq!(session.cut(), cut);
    assert_eq!(session.device_state(FIRST).unwrap().actions, 1);
    assert_eq!(hash(&mut session), before);
    assert!(session.system.history_stamp() == history);
}

#[test]
fn a_guest_reads_live_pad_levels_after_file_and_event_replay() {
    let mut live = session(Area::EuropePal);
    live.accept_event(&sample(FIRST, 1)).unwrap(); // B
    live.accept_event(&sample(SECOND, 1 << 12)).unwrap(); // L
    live.accept_event(&sample(CONSOLE, 1 << 16)).unwrap();
    assert!(live.run_field(0).unwrap().is_some());
    assert_eq!(live.system.saturn_backup()[0], 0x5E);
    let cut = live.cut();
    let file = live.save_file().unwrap();
    let mut replay = session(Area::EuropePal);
    let report = replay.load_file(&file).unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Exact);
    assert_eq!(replay.cut(), cut);
    for path in [FIRST, SECOND, CONSOLE] {
        assert_eq!(replay.device_state(path), live.device_state(path));
    }
    assert_eq!(replay.device_state(CONSOLE).unwrap().actions, 1 << 16);
    assert!(replay.system.machine().reset_button());

    let mut change = sample(FIRST, 1 << 1); // A replaces B
    change.at = Some(cut);
    let mut wire = Vec::new();
    wire::encode_event(&change, &mut wire);
    live.accept_event(&change).unwrap();
    let decoded = wire::decode_event(&mut wire.as_slice()).unwrap();
    replay.accept_event(&decoded).unwrap();
    for running in [&mut live, &mut replay] {
        let frame = running.run_field(1).unwrap().unwrap();
        assert_eq!((frame.width, frame.height), (320, 288));
        let field = *frame.field.unwrap();
        assert_eq!((field.index, field.start), (1, cut));
        assert_eq!(field.end, running.cut());
        assert_eq!(running.system.saturn_backup()[0], 0x5B);
        running.accept_event(&sample(CONSOLE, 0)).unwrap();
        assert!(!running.system.machine().reset_button());
        assert_eq!(running.device_state(SECOND).unwrap().actions, 1 << 12);
    }
    assert_eq!(hash(&mut replay), hash(&mut live));

    let before = hash(&mut live);
    assert!(live.load_file(&file[..file.len() - 1]).is_err());
    assert_eq!(hash(&mut live), before);
}
