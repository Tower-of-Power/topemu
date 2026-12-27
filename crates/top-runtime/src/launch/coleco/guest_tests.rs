// SPDX-License-Identifier: MPL-2.0
//! Z80 programs assembled here for the firmware socket. No external media.

use std::{fs, time::Duration};

use top_host_api::{
    CoreSession, DevicePath, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, PortSet,
    ResetKind, RunControl, RunOutcome, StateContext, VideoOut, keys::KeySet,
};
use top_session::save_set::DetachReason;

use super::*;
use crate::{
    input::{
        Button, Control, ControlChange, Input, InputProvider, Layout, TrackballInput,
        declared_devices,
    },
    save_media::SaveMedia,
};

fn program(code: &[u8]) -> SelectedFirmware {
    let mut bytes = vec![0; 8192];
    bytes[..code.len()].copy_from_slice(code);
    SelectedFirmware {
        profile: profile(None),
        bytes: bytes.into(),
        path: "synthetic".into(),
    }
}

struct Discard;

impl top_host_api::AudioSink for Discard {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Discard {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn field(session: &mut ColecoSession, phase: ExecutionPhase) {
    let mut out = FrameOutputs {
        audio: &mut Discard,
        effects: &mut Discard,
        video: VideoOut::None,
    };
    let control = RunControl {
        video: false,
        audio: false,
        audio_never_needed: false,
        phase,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
}

#[test]
fn roller_guest_sees_both_axes_and_the_second_hand_controller() {
    struct Desk;
    impl InputProvider for Desk {
        fn mouse(&mut self) -> TrackballInput {
            // At 64 steps per 200 counts, two forward and one backward.
            TrackballInput {
                delta: [7, -4],
                buttons: 0,
            }
        }

        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            change(ControlChange {
                control: Control::Gamepad(1, Button::B),
                pressed: true,
            });
        }
    }

    let code = program(&[
        0xf3, 0xd3, 0xc0, // DI, joystick strobe
        0xdb, 0xff, 0x32, 0x00, 0x70, // record Y and the second fire button
        0xdb, 0xfc, 0xcb, 0x7f, 0x28, 0xfa, // wait for D7 of X
        0x32, 0x01, 0x70, // record X
        0xd3, 0x80, 0xdb, 0xff, 0x32, 0x02, 0x70, // second keypad
        0x76,
    ]);
    let setup = Hardware::from_options(|key| (key == CONTROLLERS_KEY).then_some("roller"));
    let mut session = open(&[0; 8192], &code, setup, None, NonZeroU64::MIN)
        .unwrap()
        .session;
    assert_eq!(session.device(0), Some(COLECO_ROLLER));
    assert_eq!(session.device(1), Some(COLECO_ROLLER));
    let mut input = Input::for_layout(Desk, Vec::new(), Layout::Declared);
    input.observe_declared(&declared_devices(session.ports()));
    input
        .latch(0, session.cut(), [None; 2], |event| {
            session.push_event(event)
        })
        .unwrap();
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Keys {
                path: DevicePath::port(1),
                down: KeySet::EMPTY.with(5),
            },
        })
        .unwrap();
    let state = session.save_bytes(StateContext::SameInstance).unwrap();
    field(&mut session, ExecutionPhase::Retained);
    let ram = session.system().machine().board().memory();
    // Y has D5 high and fire low. X has D5 low and fire high.
    assert_eq!([0, 1, 2].map(|i| ram.read_ram(i)), [0xaf, 0xcf, 0x73]);
    let end = session.state_hash().unwrap();
    session
        .load_bytes(StateContext::SameInstance, &state)
        .unwrap();
    field(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.state_hash().unwrap(), end);
}

// Each LD ($FFxx),A drives one wire. Read acknowledgements and data
// through the board's D0, with SDA released during the ninth clock.
const LOW: u8 = 0xc0;
const HIGH: u8 = 0xd0;
const ZERO: u8 = 0xe0;
const ONE: u8 = 0xf0;
const BLANK_CART: &[u8] = &[0; 65536];

fn pins(code: &mut Vec<u8>, edges: &[u8]) {
    for &edge in edges {
        code.extend([0x32, edge, 0xff]);
    }
}

fn send(code: &mut Vec<u8>, byte: u8, reply: u8) {
    for bit in (0..8).rev() {
        pins(
            code,
            &[if byte & (1 << bit) == 0 { ZERO } else { ONE }, HIGH, LOW],
        );
    }
    pins(code, &[ONE, HIGH]);
    code.extend([0x3a, 0x80, 0xff, 0xe6, 1, 0x32, reply, 0x70]);
    pins(code, &[LOW]);
}

/// Write across a 16-byte page boundary in block 2 of a 24C08.
/// Test busy polling, wait over 5 ms, then do a random read at $20F.
fn serial_program(write: bool) -> SelectedFirmware {
    let mut code = vec![0xf3];
    if write {
        pins(&mut code, &[ZERO, LOW]);
        for (byte, reply) in [(0xa4, 0), (0x0f, 1), (0x96, 2), (0x3b, 3)] {
            send(&mut code, byte, reply);
        }
        pins(&mut code, &[ZERO, HIGH, ONE]); // STOP
        pins(&mut code, &[ZERO, LOW]);
        send(&mut code, 0xa4, 4); // NACK while programming
        pins(&mut code, &[ZERO, HIGH, ONE]);
        for _ in 0..6 {
            code.extend([0x06, 0, 0x10, 0xfe]); // LD B,0 / DJNZ $
        }
    }
    pins(&mut code, &[ZERO, LOW]);
    send(&mut code, 0xa4, 5);
    send(&mut code, 0x0f, 6);
    pins(&mut code, &[ONE, HIGH, ZERO, LOW]); // repeated START
    send(&mut code, 0xa5, 7);
    code.extend([0x0e, 0]); // LD C,0
    for _ in 0..8 {
        pins(&mut code, &[HIGH]);
        code.extend([0x3a, 0x80, 0xff, 0x0f, 0xcb, 0x11]); // RRCA / RL C
        pins(&mut code, &[LOW]);
    }
    pins(&mut code, &[ONE, HIGH, LOW, ZERO, HIGH, ONE]); // NACK and STOP
    code.extend([0x79, 0x32, 8, 0x70, 0x76]); // LD A,C / report / HALT
    program(&code)
}

#[test]
fn activision_guest_programs_polls_and_reopens_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = vec![0; 65536];
    image[..2].copy_from_slice(&[0x55, 0xaa]);
    let setup = Hardware::from_options(|key| (key == BOARD_KEY).then_some("24c08"));
    let start = |write| {
        open(
            &image,
            &serial_program(write),
            setup,
            Some(dir.path().to_owned().into()),
            NonZeroU64::MIN,
        )
    };
    let mut console = start(true).unwrap();
    let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
    let session = &mut console.session;
    let before = session.save_bytes(StateContext::SameInstance).unwrap();
    field(session, ExecutionPhase::Speculative);
    assert!(session.saves().offer(EEPROM_SAVE).is_none());
    session
        .load_bytes(StateContext::SameInstance, &before)
        .unwrap();
    field(session, ExecutionPhase::Retained);
    let ram = session.system().machine().board().memory();
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|i| ram.read_ram(i)),
        [0, 0, 0, 0, 1, 0, 0, 0, 0x96]
    );
    session.reset(ResetKind::PowerOn).unwrap();
    let mut expected = [0xff; 1024];
    expected[0x20f] = 0x96;
    expected[0x200] = 0x3b;
    assert_eq!(
        session.system().machine().board().eeprom_bytes().unwrap(),
        expected
    );
    media.commit(Duration::ZERO, &mut console).unwrap();
    media.close(&mut console).unwrap();
    drop(console);
    let path = dir
        .path()
        .join(format!("coleco-{}.sav", crate::content_key::image(&image)));
    assert_eq!(fs::read(&path).unwrap(), expected);
    let mut next = start(false).unwrap();
    field(&mut next.session, ExecutionPhase::Retained);
    assert_eq!(
        next.session.system().machine().board().memory().read_ram(8),
        0x96
    );
    drop(next);
    let mut other = start(true).unwrap();
    other
        .session
        .load_bytes(StateContext::File, &before)
        .unwrap();
    assert_eq!(
        other.session.saves().detached(EEPROM_SAVE),
        Some(DetachReason::Loaded)
    );
    drop(other);
    fs::write(&path, [1; 16]).unwrap();
    assert_eq!(
        start(true).err().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&path).unwrap(), [1; 16]);
}

#[test]
fn activision_guest_addresses_the_last_page_of_each_part() {
    for (setting, address, capacity, page) in [
        ("24c02", &[0xa0, 0xff][..], 256, 8),
        ("24c08", &[0xa6, 0xff], 1024, 16),
        ("24c16", &[0xae, 0xff], 2048, 16),
        ("24c256", &[0xa0, 0x7f, 0xff], 32768, 64),
    ] {
        let mut code = vec![0xf3];
        pins(&mut code, &[ZERO, LOW]);
        for &byte in address {
            send(&mut code, byte, 0);
        }
        send(&mut code, 0x35, 1);
        send(&mut code, 0x72, 2);
        pins(&mut code, &[ZERO, HIGH, ONE]);
        code.push(0x76);
        let setup = Hardware::from_options(|key| (key == BOARD_KEY).then_some(setting));
        let mut console = open(BLANK_CART, &program(&code), setup, None, NonZeroU64::MIN).unwrap();
        field(&mut console.session, ExecutionPhase::Retained);
        let mut expected = vec![0xff; capacity];
        expected[capacity - 1] = 0x35;
        expected[capacity - page] = 0x72;
        let board = console.session.system().machine().board();
        assert_eq!(board.eeprom_bytes().unwrap(), expected);
    }
}

#[test]
fn activision_guest_resumes_inside_a_transfer_and_a_busy_page() {
    let setup = Hardware::from_options(|key| (key == BOARD_KEY).then_some("24c08"));
    let write = serial_program(true);
    // Each LD B,0 / DJNZ $ takes 3587 clocks including the fetch waits.
    // Leave about 2300 clocks to the first field cut (busy after STOP),
    // or another 100 iterations less (still shifting a data byte).
    for extra in [0, 100] {
        let mut code = [0x06, 0, 0x10, 0xfe].repeat(16);
        if extra != 0 {
            code.extend([0x06, extra, 0x10, 0xfe]);
        }
        code.extend_from_slice(&write.bytes[..2048]);
        let firmware = program(&code);
        let boot = || {
            open(BLANK_CART, &firmware, setup, None, NonZeroU64::MIN)
                .unwrap()
                .session
        };
        let mut session = boot();
        field(&mut session, ExecutionPhase::Retained);
        assert_eq!(
            session.system().machine().board().eeprom_bytes().unwrap(),
            [0xff; 1024]
        );
        let file = session.save_bytes(StateContext::File).unwrap();
        let mut next = boot();
        next.load_bytes(StateContext::File, &file).unwrap();
        let mut unplugged = boot();
        unplugged.load_bytes(StateContext::File, &file).unwrap();
        unplugged.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(
            unplugged.system().machine().board().eeprom_bytes().unwrap(),
            [0xff; 1024]
        );
        field(&mut session, ExecutionPhase::Retained);
        field(&mut next, ExecutionPhase::Retained);
        assert_eq!(session.state_hash().unwrap(), next.state_hash().unwrap());
        let board = next.system().machine().board();
        assert_eq!(board.memory().read_ram(8), 0x96);
        assert_eq!(board.eeprom_bytes().unwrap()[0x200], 0x3b);
    }
}

#[test]
fn sgm_guest_pages_upper_ram_and_firmware_independently() {
    let firmware = program(&[0xc3, 0x02, 0x80]); // run entirely from the cartridge
    let mut image = vec![0x55, 0xaa];
    image.extend([
        0x3e, 0x11, 0x32, 0x00, 0x60, // console RAM
        0x3e, 1, 0xd3, 0x53, // enable 24 KiB
        0x3e, 0x22, 0x32, 0x00, 0x20, // first byte
        0x3e, 0x33, 0x32, 0x00, 0x60, 0x3e, 0x44, 0x32, 0x00, 0x64, // no mirror
        0x3e, 0x55, 0x32, 0xff, 0x7f, // last byte
        0x3e, 0x0d, 0xd3, 0x7f, // hide firmware
        0x3e, 0x66, 0x32, 0x00, 0x00, 0xaf, 0xd3,
        0x53, // expose console RAM, leave low RAM visible
        0x3a, 0x00, 0x00, 0x32, 0x01, 0x60, 0x3e, 0x0f, 0xd3, 0x7f, // firmware visible again
        0x3a, 0x00, 0x00, 0x32, 0x02, 0x60, 0x3e, 1, 0xd3, 0x53, // re-enable 24 KiB
        0x76,
    ]);
    for (setting, fitted) in [("off", false), ("on", true)] {
        let setup = Hardware::from_options(|key| (key == MODULE_KEY).then_some(setting));
        let mut console = open(&image, &firmware, setup, None, NonZeroU64::MIN).unwrap();
        field(&mut console.session, ExecutionPhase::Retained);
        let board = console.session.system().machine().board();
        assert_eq!(board.module().is_some(), fitted);
        if fitted {
            assert_eq!(
                [0, 1, 2].map(|i| board.memory().read_ram(i)),
                [0x11, 0x66, 0xc3]
            );
            let mapped = [0x2000, 0x6000, 0x6400, 0x7fff].map(|at| board.peek_memory(at).unwrap());
            assert_eq!(mapped, [0x22, 0x33, 0x44, 0x55]);
        } else {
            assert_eq!(board.peek_memory(0x2000), None);
            assert_eq!(board.peek_memory(0x6000), Some(0x44));
            assert_eq!(board.peek_memory(0x6001), Some(0xc3));
        }
    }
}

fn facts(image: &[u8], fields: &str) -> Table {
    let hash = sha1::Sha1::digest(image);
    let text = format!(
        "version = 1\n[[coleco]]\nhash = '{hash:x}'\nsource = 'fixture'\nconfidence = 'single-source'\nfacts = {{ {fields} }}"
    );
    Table::load(text.as_bytes()).unwrap()
}

#[test]
fn catalogue_boards_still_check_geometry_and_misses_keep_the_header_rule() {
    let mut image = vec![0; 128 * 1024];
    let catalogue = Catalogue {
        reviewed: facts(&image, "board = 'megacart'"),
        user: facts(BLANK_CART, "board = 'standard'"),
    };
    let resolve = |image: &[u8]| Hardware::default().resolve(image, &catalogue);
    assert_eq!(
        resolve(&image).unwrap().cartridge().kind(),
        Some(BoardKind::MegaCart)
    );
    assert!(matches!(
        resolve(BLANK_CART),
        Err(CartridgeError::TooLargeForStandard { .. })
    ));
    image[0] = 1;
    assert!(matches!(
        resolve(&image),
        Err(CartridgeError::UnknownBoard { .. })
    ));
    image[0x1_c000..0x1_c002].copy_from_slice(&[0x55, 0xaa]);
    assert_eq!(
        resolve(&image).unwrap().cartridge().kind(),
        Some(BoardKind::MegaCart)
    );
    let stock = resolve(&image[..8192]).unwrap();
    assert_eq!(stock.cartridge().kind(), Some(BoardKind::Standard));
    assert_eq!(stock.ports(), [COLECO_HAND; 2]);
    assert!(!stock.sgm);
}

#[test]
fn catalogue_requirements_reach_both_session_ports_and_the_module() {
    let image = [0; 8192];
    let firmware = program(&[0x76]);
    for (name, ports) in [
        ("roller", [COLECO_ROLLER; 2]),
        ("super-action", [COLECO_SUPER_ACTION; 2]),
        ("steering", [COLECO_DRIVING, COLECO_HAND]),
    ] {
        let catalogue = Catalogue {
            reviewed: facts(&image, "board = 'standard', sgm = true"),
            user: facts(&image, &format!("controller = '{name}'")),
        };
        let launch = Hardware::default().resolve(&image, &catalogue).unwrap();
        assert_eq!(launch.ports(), ports);
        let mut session = launch
            .open(&firmware, None, NonZeroU64::MIN)
            .unwrap()
            .session;
        for _ in 0..2 {
            assert_eq!([session.device(0), session.device(1)], ports.map(Some));
            assert!(session.system().machine().board().module().is_some());
            session.reset(ResetKind::PowerOn).unwrap();
        }
    }
}

#[test]
fn catalogue_eeprom_is_selected_before_opening_the_content_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!(
        "coleco-{}.sav",
        crate::content_key::image(BLANK_CART)
    ));
    let firmware = program(&[0x76]);
    let saves = || Some(dir.path().to_owned().into());
    for (name, capacity) in [
        ("24c02", 256),
        ("24c08", 1024),
        ("24c16", 2048),
        ("24c256", 32768),
    ] {
        let catalogue = Catalogue {
            reviewed: facts(
                BLANK_CART,
                "board = 'activision', sgm = true, controller = 'roller'",
            ),
            user: facts(BLANK_CART, &format!("eeprom = '{name}'")),
        };
        let setup = Hardware::from_options(|key| match key {
            MODULE_KEY => Some("off"),
            CONTROLLERS_KEY => Some("hands"),
            _ => None,
        });
        let resolve = || setup.resolve(BLANK_CART, &catalogue).unwrap();
        let data = vec![0x5a; capacity];
        fs::write(&path, &data).unwrap();
        let launch = resolve();
        assert_eq!(launch.cartridge().eeprom().unwrap().capacity(), capacity);
        let console = launch.open(&firmware, saves(), NonZeroU64::MIN).unwrap();
        let board = console.session.system().machine().board();
        assert_eq!(board.eeprom_bytes(), Some(data.as_slice()));
        assert!(board.module().is_none());
        assert_eq!(console.session.device(0), Some(COLECO_HAND));
        drop(console);

        fs::write(&path, [0; 8]).unwrap();
        assert_eq!(
            resolve()
                .open(&firmware, saves(), NonZeroU64::MIN)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
        let bare = Hardware::from_options(|key| (key == BOARD_KEY).then_some("activision"));
        let launch = bare.resolve(BLANK_CART, &catalogue).unwrap();
        assert_eq!(launch.ports(), [COLECO_ROLLER; 2]);
        let console = launch.open(&firmware, saves(), NonZeroU64::MIN).unwrap();
        assert!(console.files.is_none());
        assert!(
            console
                .session
                .system()
                .machine()
                .board()
                .module()
                .is_some()
        );
        assert_eq!(fs::read(&path).unwrap(), [0; 8]);
    }
}

#[test]
fn catalogue_provenance_does_not_change_replay_but_fitted_hardware_does() {
    let firmware = serial_program(true);
    let catalogue = Catalogue {
        reviewed: facts(
            BLANK_CART,
            "eeprom = '24c08', sgm = true, controller = 'roller'",
        ),
        ..Catalogue::default()
    };
    let mut automatic = Hardware::default()
        .resolve(BLANK_CART, &catalogue)
        .unwrap()
        .open(&firmware, None, NonZeroU64::MIN)
        .unwrap()
        .session;
    let manual = Hardware::from_options(|key| match key {
        BOARD_KEY => Some("24c08"),
        MODULE_KEY => Some("on"),
        CONTROLLERS_KEY => Some("roller"),
        _ => None,
    });
    let mut explicit = open(BLANK_CART, &firmware, manual, None, NonZeroU64::MIN)
        .unwrap()
        .session;
    assert_eq!(
        automatic.state_hash().unwrap(),
        explicit.state_hash().unwrap()
    );
    let file = automatic.save_bytes(StateContext::File).unwrap();
    explicit.load_bytes(StateContext::File, &file).unwrap();
    field(&mut automatic, ExecutionPhase::Retained);
    field(&mut explicit, ExecutionPhase::Retained);
    assert_eq!(
        automatic.state_hash().unwrap(),
        explicit.state_hash().unwrap()
    );
    for (option, value) in [(BOARD_KEY, "24c16"), (MODULE_KEY, "off")] {
        let changed = Hardware::from_options(|key| (key == option).then_some(value));
        let mut session = changed
            .resolve(BLANK_CART, &catalogue)
            .unwrap()
            .open(&firmware, None, NonZeroU64::MIN)
            .unwrap()
            .session;
        assert!(session.load_bytes(StateContext::File, &file).is_err());
    }
}
