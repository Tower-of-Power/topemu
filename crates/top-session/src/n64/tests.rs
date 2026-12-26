// SPDX-License-Identifier: MPL-2.0
//! The session with a small program of our own.

use alloc::{vec, vec::Vec};

use top_core::n64::{Boot, Cic, FlashModel, SaveKind, button};
use top_core::work::Serial;
use top_host_api::{
    ControlError, DeviceInput, DevicePath, RumbleMotor, VideoStandard, controls::AXES,
    saves::SaveSize,
};

use crate::save_set::SaveKey;

use super::*;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const NO_VIDEO: RunControl = RunControl {
    video: false,
    ..RETAIN
};
const PORT: DevicePath = DevicePath::port(0);
const SOCKET: DevicePath = DevicePath {
    port: 0,
    sockets: [1, 0, 0],
};

/// The row of pixels that every line of the picture shows.
const ROW: u32 = 0x10_0000;
const ROW_PIXELS: u32 = 320;

const T0: u32 = 8;
const T1: u32 = 9;
const T2: u32 = 10;

/// Machine code that runs from the memory of the signal processor.
struct Program(Vec<u32>);

impl Program {
    /// LUI and ORI.
    fn load(&mut self, register: u32, value: u32) {
        self.0.extend([
            0x3c00_0000 | register << 16 | value >> 16,
            0x3400_0000 | register << 21 | register << 16 | value & 0xffff,
        ]);
    }

    /// Stores a word at a physical address, without the cache.
    fn store(&mut self, address: u32, value: u32) {
        self.load(T0, value);
        self.load(T1, 0xa000_0000 | address);
        self.0.push(0xad28_0000); // SW t0, 0(t1)
    }

    /// Switches the two modules of main memory on (`top_n64::rdram`).
    fn memory(&mut self) {
        self.store(0x0470_0008, 0);
        self.store(0x0470_000c, 0x14);
        // The delay register takes its first write as a repeated one.
        self.store(0x0430_0000, 0x10f);
        self.store(0x03f8_0008, 0x1808_2838);
        // All go away, and each comes back to its place with its current.
        self.store(0x03f8_0004, 0x8000_0000);
        for index in 0..2 {
            self.store(0x03f0_8004, index << 27);
            self.store(0x03f0_000c + (index << 11), 0xc600_0000);
        }
    }

    /// Writes the row: the number of a pixel is its colour.
    fn row(&mut self) {
        self.load(T0, 0);
        self.load(T1, 0xa000_0000 | ROW);
        self.load(T2, 0xa000_0000 | (ROW + 4 * ROW_PIXELS));
        self.0.extend([
            0xad28_0000, // SW t0, 0(t1)
            0x2529_0004, // ADDIU t1, t1, 4
            0x152a_fffd, // BNE t1, t2, to the store
            0x2508_0100, // ADDIU t0, t0, 0x100
        ]);
    }

    /// The picture of the development kit's 320 by 237 mode, with no step
    /// from line to line.
    fn video(&mut self) {
        for (register, value) in [
            (1, ROW),
            (2, ROW_PIXELS),
            (5, 0x03e5_2239),
            (6, 525),
            (7, 3093),
            (8, 0x0c15_0c15),
            (9, 0x006c_02ec),
            (10, 0x025 << 16 | 0x1ff),
            (12, 0x200),
            (13, 0),
            (0, 0x303),
        ] {
            self.store(0x0440_0000 + 4 * register, value);
        }
    }

    /// Switches the motor of the pak in the first controller on.
    fn motor(&mut self) {
        // The pak answers after an info command has announced it.
        self.joybus(&[1, 3, 0x00, 0xff, 0xff, 0xff]);
        // 32 bytes to address 0xC000, and room for the answer.
        let mut write = [1; 38];
        write[..5].copy_from_slice(&[35, 1, 0x03, 0xc0, 0x1b]);
        self.joybus(&write);
    }

    /// Sends a command to the first controller.
    fn joybus(&mut self, command: &[u8]) {
        let mut frame = [0; 64];
        frame[..command.len()].copy_from_slice(command);
        frame[command.len()] = 0xfe; // the end
        frame[63] = 1;
        for (address, word) in (0x1fc0_07c0..).step_by(4).zip(frame.chunks_exact(4)) {
            self.store(address, u32::from_be_bytes(word.try_into().unwrap()));
            self.wait();
        }
        // The frame runs when the block is read.
        self.store(0x0480_0000, 0x4000);
        self.store(0x0480_0004, 0x1fc0_07c0);
        self.wait();
    }

    /// Waits until the serial interface is ready.
    fn wait(&mut self) {
        self.load(T1, 0xa480_0018);
        // LW t0, 0(t1); ANDI t0, t0, 3; BNE t0, r0, to the load; NOP
        self.0.extend([0x8d28_0000, 0x3108_0003, 0x1500_fffd, 0]);
    }

    fn cartridge(mut self) -> Box<[u8]> {
        // DDIV r0, t1; BEQ r0, r0, to the division; NOP
        self.0.extend([0x0009_001e, 0x1000_fffe, 0]);
        let mut image = vec![0; 0x2000].into_boxed_slice();
        image[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        assert!(self.0.len() <= 0x3f0);
        for (bytes, word) in image[0x40..].chunks_exact_mut(4).zip(self.0) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        image
    }
}

fn boot(cartridge: Box<[u8]>) -> N64Boot {
    N64Boot {
        launch: Launch {
            standard: Standard::Ntsc,
            expansion_pak: false,
            boot: Boot::Direct,
            cartridge,
            chip: Some(Cic::Nus6102),
            save: SaveKind::Eeprom4k,
            clock: false,
            clock_start: top_time::civil::CivilTime::Y2000,
            clock_away: None,
        },
        save: None,
        cards: [const { None }; 4],
        fitting: Fitting::default(),
    }
}

/// A console that shows the row.
fn session() -> N64Session {
    let mut program = Program(Vec::new());
    program.memory();
    program.row();
    program.video();
    N64Session::boot(boot(program.cartridge()), NonZeroU64::MIN, &Serial).unwrap()
}

#[derive(Default)]
struct Sound {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first = batch.first;
        self.frames.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run one field and return its pixels, with the sound.
fn run(session: &mut N64Session) -> (Vec<u32>, Sound) {
    let mut sound = Sound::default();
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
    assert_eq!([frame.width, frame.height, frame.pitch], [640, 240, 2560]);
    let pixels = frame
        .pixels
        .chunks_exact(4)
        .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()))
        .collect();
    (pixels, sound)
}

fn speculate(session: &mut N64Session) {
    let control = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sound::default(),
        effects: &mut NoEffects,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
}

fn device(path: DevicePath, actions: u32, stick: [i32; 2]) -> HostEventKind {
    let mut axes = [0; AXES];
    axes[..2].copy_from_slice(&stick);
    HostEventKind::Device {
        path,
        input: DeviceInput { actions, axes },
    }
}

fn event(session: &mut N64Session, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn plug(session: &mut N64Session, port: usize, choice: &str) -> Result<(), EventError> {
    let key = N64_PORT_KEYS[port].into();
    let value = choice.into();
    event(session, HostEventKind::Option { key, value })?;
    assert_eq!(session.value(N64_PORT_KEYS[port]), Some(choice));
    Ok(())
}

#[test]
fn a_field_has_its_picture_in_the_middle_and_its_sound() {
    let mut session = session();
    let (_, before) = run(&mut session);
    // The program has changed the registers during the first fields.
    let (_, middle) = run(&mut session);
    let (pixels, sound) = run(&mut session);
    assert_eq!(session.system().machine().stop(), None);

    // Two dots for each pixel, without the black ones at the ends.
    let expected: Vec<u32> = (0..640)
        .map(|dot| if (8..633).contains(&dot) { dot / 2 } else { 0 })
        .collect();
    let lit: Vec<bool> = pixels
        .chunks_exact(640)
        .map(|row| {
            let lit = row.iter().any(|pixel| *pixel != 0);
            assert!(!lit || row == expected);
            lit
        })
        .collect();
    let above = lit.iter().take_while(|lit| !**lit).count();
    let below = lit.iter().rev().take_while(|lit| !**lit).count();
    assert_eq!(lit.iter().filter(|lit| **lit).count(), 237);
    assert_eq!(above + below, 3);
    assert!(above.abs_diff(below) == 1, "{above} and {below}");

    // 263 lines of 3,094 video clocks are 802.3 frames.
    assert!((802..=803).contains(&sound.frames.len()));
    assert_eq!(before.first, 0);
    assert_eq!(sound.first, middle.first + middle.frames.len() as u64);
    assert!(session.digests().is_some());
    let info = session.retained_picture().unwrap().field.unwrap();
    assert!(info.complete && info.aligned);
    assert_eq!(info.standard, VideoStandard::Ntsc);
    assert_eq!(info.end, session.cut());
}

#[test]
fn the_nominal_rate_is_that_of_the_standard() {
    for (standard, height, millihertz) in [
        (Standard::Ntsc, 240, 59_826),
        (Standard::Pal, 288, 49_920),
        (Standard::Mpal, 240, 59_837),
    ] {
        let mut boot = boot(Program(Vec::new()).cartridge());
        boot.launch.standard = standard;
        let session = N64Session::boot(boot, NonZeroU64::MIN, &Serial).unwrap();
        let info = session.av_info();
        assert_eq!([info.width, info.height], [640, height]);
        let rate = info.fps.numerator * 1_000 / info.fps.denominator;
        assert_eq!(rate, millihertz, "{standard:?}");
    }
}

#[test]
fn a_controller_takes_its_buttons_and_the_stick() {
    let mut session = session();
    assert_eq!(session.device(0), Some(N64_CONTROLLER));
    assert_eq!(session.device(1), Some(N64_NOTHING));
    assert_eq!(session.device(PORTS), None);
    let kind = device(PORT, 1 | 1 << 16, [-85, -20]);
    event(&mut session, kind).unwrap();
    let controller = session.system().machine().controller(PORT).unwrap();
    assert_eq!(controller.buttons, button::A | button::C_UP);
    // Left and down.
    assert_eq!([controller.stick_x, controller.stick_y], [0xab, 0xec]);
    let state = session.device_state(PORT).unwrap();
    assert_eq!(
        (state.actions, &state.axes[..2]),
        (0x1_0001, &[-85, -20][..])
    );

    // Nothing that is refused changes anything.
    let pad = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    for (kind, error) in [
        (pad, EventError::Unsupported),
        (device(PORT, 0, [86, 0]), EventError::Refused),
        (device(PORT, 1 << 9, [0; 2]), EventError::Refused),
        (
            device(DevicePath::port(1), 0, [0; 2]),
            EventError::Unsupported,
        ),
        (device(SOCKET, 0, [0; 2]), EventError::Unsupported),
        (
            device(DevicePath::CONSOLE, 1 << 17, [0; 2]),
            EventError::Refused,
        ),
    ] {
        assert_eq!(event(&mut session, kind), Err(error));
    }
    assert_eq!(session.device_state(PORT), Some(state));
    assert_eq!(session.set_device(0, 2), Err(ControlError::Invalid));
    assert_eq!(session.set_device(PORTS, 1), Err(ControlError::Invalid));

    // The same device again is no new device.
    session.set_device(0, N64_CONTROLLER).unwrap();
    assert_eq!(session.device_state(PORT), Some(state));
    session.set_device(1, N64_CONTROLLER).unwrap();
    event(&mut session, device(DevicePath::port(1), 1 << 3, [0; 2])).unwrap();
    session.set_device(0, N64_NOTHING).unwrap();
    assert!(session.controls(PORT).is_none() && session.device_state(PORT).is_none());
    let second = session.device_state(DevicePath::port(1)).unwrap();
    assert_eq!(second.actions, 1 << 3);
}

#[test]
fn a_rumble_pak_moves_the_motor_of_its_port() {
    let mut program = Program(Vec::new());
    program.memory();
    program.motor();
    let boot = boot(program.cartridge());
    let mut session = N64Session::boot(boot, NonZeroU64::MIN, &Serial).unwrap();
    assert_eq!(session.levels(), Some(&[][..]));
    assert_eq!(session.socket_devices(SOCKET).len(), 4);
    plug(&mut session, 0, "rumble-pak").unwrap();
    assert_eq!(session.controls(SOCKET), Some(&RUMBLE_PAK));
    let level = |strength| {
        [Level::Rumble {
            at: SOCKET,
            motor: RumbleMotor::Strong,
            strength,
        }]
    };
    assert_eq!(session.levels(), Some(&level(0)[..]));
    run(&mut session);
    assert_eq!(session.system().machine().stop(), None);
    assert_eq!(session.levels(), Some(&level(u16::MAX)[..]));
    let state = session.save_bytes(StateContext::File).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.levels(), Some(&level(0)[..]));
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.levels(), Some(&level(u16::MAX)[..]));
    plug(&mut session, 0, "controller").unwrap();
    assert_eq!(session.levels(), Some(&[][..]));
}

#[test]
fn a_pak_changes_while_the_machine_runs() {
    let mut boot = boot(Program(Vec::new()).cartridge());
    boot.cards[0] = Some(vec![5; CONTROLLER_PAK_BYTES]);
    let mut session = N64Session::boot(boot, NonZeroU64::MIN, &Serial).unwrap();
    let attach = |session: &mut N64Session, path, device| {
        event(session, HostEventKind::Attach { path, device })
    };
    assert_eq!(session.socket_device(SOCKET), Some(N64_CONTROLLER_PAK));
    run(&mut session);
    attach(&mut session, SOCKET, N64_NO_PAK).unwrap();
    assert_eq!(session.socket_device(SOCKET), Some(N64_NO_PAK));
    assert_eq!(session.value(N64_PORT_KEYS[0]), Some("controller"));
    attach(&mut session, SOCKET, N64_RUMBLE_PAK).unwrap();
    assert_eq!(session.socket_device(SOCKET), Some(N64_RUMBLE_PAK));
    assert_eq!(session.controls(SOCKET), Some(&RUMBLE_PAK));
    run(&mut session);

    // A state knows what was in the connector.
    let state = session.save_bytes(StateContext::File).unwrap();
    attach(&mut session, SOCKET, N64_NO_PAK).unwrap();
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.socket_device(SOCKET), Some(N64_RUMBLE_PAK));

    // The pak with data has an event of its own, and nothing changed.
    let deeper = DevicePath {
        port: 0,
        sockets: [1, 1, 0],
    };
    let elsewhere = DevicePath {
        port: 0,
        sockets: [2, 0, 0],
    };
    for (path, device) in [
        (SOCKET, N64_CONTROLLER_PAK),
        (SOCKET, 9),
        (deeper, N64_NO_PAK),
        (elsewhere, N64_NO_PAK),
        (PORT, 9),
        (DevicePath::port(PORTS), N64_NOTHING),
        (DevicePath::CONSOLE, N64_NOTHING),
    ] {
        let refused = attach(&mut session, path, device);
        assert_eq!(refused, Err(EventError::Unsupported), "{path:?} {device}");
    }
    assert_eq!(session.socket_device(SOCKET), Some(N64_RUMBLE_PAK));

    // The pak goes with its controller. The card of the port has its contents.
    attach(&mut session, PORT, N64_NOTHING).unwrap();
    assert_eq!(session.device(0), Some(N64_NOTHING));
    assert_eq!(session.socket_device(SOCKET), None);
    let empty = attach(&mut session, SOCKET, N64_RUMBLE_PAK);
    assert_eq!(empty, Err(EventError::Unsupported));
    attach(&mut session, PORT, N64_CONTROLLER).unwrap();
    assert_eq!(session.socket_device(SOCKET), Some(N64_NO_PAK));
    plug(&mut session, 0, "controller-pak").unwrap();
    assert_eq!(session.controller_pak(0).unwrap()[0], 5);
}

#[test]
fn media_go_in_and_come_out() {
    let cartridge = || Program(Vec::new()).cartridge();
    let mut with_save = boot(cartridge());
    with_save.save = Some(vec![7; 512]);
    let contents = vec![9; CONTROLLER_PAK_BYTES];
    with_save.cards[0] = Some(contents.clone());
    let mut session = N64Session::boot(with_save, NonZeroU64::MIN, &Serial).unwrap();
    assert_eq!(session.cartridge_save(), [7; 512]);
    assert_eq!(session.controller_pak(0), Some(&contents[..]));
    // A pak without a motor declares nothing.
    assert!(session.controls(SOCKET).is_none());
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cartridge_save(), [7; 512]);
    assert_eq!(session.controller_pak(0), Some(&contents[..]));

    let mut wrong = boot(cartridge());
    wrong.save = Some(vec![7; 511]);
    assert_eq!(
        N64Session::boot(wrong, NonZeroU64::MIN, &Serial).err(),
        Some(N64BootError::Save {
            expected: 512,
            found: 511
        })
    );
    let mut wrong = boot(cartridge());
    wrong.cards[2] = Some(vec![0; 3]);
    assert_eq!(
        N64Session::boot(wrong, NonZeroU64::MIN, &Serial).err(),
        Some(N64BootError::Card { port: 2, found: 3 })
    );
    let mut short = boot(vec![0; 16].into());
    short.launch.chip = None;
    assert_eq!(
        N64Session::boot(short, NonZeroU64::MIN, &Serial).err(),
        Some(N64BootError::Launch(LaunchError::CartridgeSize(16)))
    );
}

#[test]
fn a_card_keeps_its_contents_while_something_else_is_plugged_in() {
    let mut boot = boot(Program(Vec::new()).cartridge());
    boot.cards = [1, 2, 3, 4].map(|fill| Some(vec![fill; CONTROLLER_PAK_BYTES]));
    let mut session = N64Session::boot(boot, NonZeroU64::MIN, &Serial).unwrap();
    let card = |session: &N64Session, port| session.controller_pak(port).map(|bytes| bytes[0]);
    assert_eq!([0, 1].map(|port| card(&session, port)), [Some(1), None]);
    for choice in ["rumble-pak", "controller", "nothing"] {
        plug(&mut session, 0, choice).unwrap();
        assert_eq!(card(&session, 0), None);
        plug(&mut session, 0, "controller-pak").unwrap();
        assert_eq!(card(&session, 0), Some(1), "{choice}");
    }
    plug(&mut session, 3, "controller-pak").unwrap();
    assert_eq!(card(&session, 3), Some(4));
    // Nothing was written, so nothing goes to a file.
    run(&mut session);
    assert_eq!(session.saves().waiting().count(), 0);

    let mut refused = |key: &str, value: &str| {
        let (key, value) = (key.into(), value.into());
        event(&mut session, HostEventKind::Option { key, value }).is_err()
    };
    assert!(refused(N64_PORT_KEYS[0], "mouse"));
    // The console is not built again while it runs.
    assert!(refused(N64_STANDARD_KEY, "pal"));
}

#[test]
fn what_a_program_writes_is_offered_after_a_confirmed_field_only() {
    let mut program = Program(Vec::new());
    program.memory();
    // The pak answers after an info command has announced it.
    program.joybus(&[1, 3, 0x00, 0xff, 0xff, 0xff]);
    // The first 32 bytes of the Controller Pak: the check of address 0 is 0.
    let mut write = [1; 38];
    write[..5].copy_from_slice(&[35, 1, 0x03, 0, 0]);
    program.joybus(&write);
    // Block 0 of the EEPROM, behind the four controllers.
    program.joybus(&[0, 0, 0, 0, 10, 1, 0x05, 0, 6, 6, 6, 6, 6, 6, 6, 6, 0xff]);
    let mut session =
        N64Session::boot(boot(program.cartridge()), NonZeroU64::MIN, &Serial).unwrap();
    let before = session.save_bytes(StateContext::File).unwrap();

    speculate(&mut session);
    assert_eq!(
        session.controller_pak(0).unwrap()[..33],
        [&[1; 32][..], &[0]].concat()
    );
    assert_eq!(session.saves().waiting().count(), 0);
    run(&mut session);
    assert_eq!(
        session.cartridge_save()[..9],
        [&[6; 8][..], &[0xff]].concat()
    );
    assert_eq!(session.saves().waiting().count(), 0);

    plug(&mut session, 0, "controller").unwrap();
    plug(&mut session, 0, "controller-pak").unwrap();
    assert_eq!(session.controller_pak(0).unwrap()[0], 0);
    session
        .load_bytes(StateContext::SameInstance, &before)
        .unwrap();
    run(&mut session);
    run(&mut session);
    let media = [
        cartridge_medium(SaveKind::Eeprom4k).unwrap(),
        card_medium(0),
    ];
    let waiting: Vec<_> = session.saves().waiting().map(|w| w.key).collect();
    assert_eq!(waiting, media.map(SaveKey::Place));
    for id in media {
        let offer = session.saves().offer(id).unwrap();
        assert!([1, 6].contains(&offer.image[0]));
    }

    // Another time with other contents does not go to the files.
    session.load_bytes(StateContext::File, &before).unwrap();
    for id in media {
        assert!(session.saves().detached(id).is_some());
    }
    assert!(session.saves().detached(card_medium(1)).is_none());
}

fn frame(command: &[u8]) -> [u8; 64] {
    let mut frame = [0; 64];
    frame[..command.len()].copy_from_slice(command);
    frame[command.len()] = 0xfe;
    frame[63] = 1;
    frame
}

fn joybus_program(frames: &[[u8; 64]]) -> Box<[u8]> {
    let mut program = Program(Vec::new());
    program.memory();
    // Copy all frames from cartridge ROM 0x1000_1000 to RDRAM 0x5000 via PI DMA.
    program.store(0x0460_0000, 0x5000);
    program.store(0x0460_0004, 0x1000_1000);
    program.store(0x0460_000c, u32::try_from(frames.len() * 64 - 1).unwrap());
    program.load(T1, 0xa460_0010);
    program.0.extend([0x8d28_0000, 0x3108_0001, 0x1500_fffd, 0]);
    for index in 0..frames.len() {
        let offset = u32::try_from(index * 64).unwrap();
        program.store(0x0480_0000, 0x5000 + offset);
        program.store(0x0480_0010, 0x1fc0_07c0);
        program.wait();
        program.store(0x0480_0000, 0x6000 + offset);
        program.store(0x0480_0004, 0x1fc0_07c0);
        program.wait();
    }

    let mut image = program.cartridge();
    for (index, bytes) in frames.iter().enumerate() {
        let start = 0x1000 + index * 64;
        image[start..start + 64].copy_from_slice(bytes);
    }

    image
}

#[test]
fn a_test_program_writes_and_reads_two_controller_pak_banks() {
    let mut write_bank0 = [0x11; 38];
    write_bank0[..5].copy_from_slice(&[35, 1, 0x03, 0x00, 0x35]);
    let mut select_bank1 = [0x01; 38];
    select_bank1[..5].copy_from_slice(&[35, 1, 0x03, 0x80, 0x01]);
    let mut write_bank1 = [0x22; 38];
    write_bank1[..5].copy_from_slice(&[35, 1, 0x03, 0x00, 0x35]);
    let mut read_block = [0; 38];
    read_block[..5].copy_from_slice(&[3, 33, 0x02, 0x00, 0x35]);
    let mut select_bank0 = [0x00; 38];
    select_bank0[..5].copy_from_slice(&[35, 1, 0x03, 0x80, 0x01]);
    let frames = [
        frame(&[1, 3, 0x00, 0xff, 0xff, 0xff]), // 0: announce pak
        frame(&write_bank0),                    // 1: bank 0[0x0020] = 0x11
        frame(&select_bank1),                   // 2: select bank 1
        frame(&write_bank1),                    // 3: bank 1[0x0020] = 0x22
        frame(&read_block),                     // 4: read bank 1[0x0020] -> 0x6100
        frame(&select_bank0),                   // 5: select bank 0
        frame(&read_block),                     // 6: read bank 0[0x0020] -> 0x6180
    ];

    let image = joybus_program(&frames);
    let mut two_bank_boot = boot(image);
    two_bank_boot.cards[0] = Some(vec![0; 2 * CONTROLLER_PAK_BYTES]);
    let mut session = N64Session::boot(two_bank_boot, NonZeroU64::MIN, &Serial).unwrap();
    run(&mut session);
    run(&mut session);
    assert_eq!(session.system().machine().stop(), None);

    let ram = session.system().machine().board().ram.bytes();
    // The 32-byte payload starts at offset 5 of each 64-byte reply frame.
    assert_eq!(&ram[0x6105..0x6105 + 32], &[0x22; 32]);
    assert_eq!(&ram[0x6185..0x6185 + 32], &[0x11; 32]);

    let pak = session.controller_pak(0).unwrap();
    assert_eq!(pak.len(), 2 * CONTROLLER_PAK_BYTES);
    assert_eq!(&pak[0x0020..0x0040], &[0x11; 32]);
    assert_eq!(
        &pak[CONTROLLER_PAK_BYTES + 0x0020..CONTROLLER_PAK_BYTES + 0x0040],
        &[0x22; 32]
    );

    // State round-trip and power cycle keep both banks.
    let state = session.save_bytes(StateContext::File).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(
        session.controller_pak(0).unwrap().len(),
        2 * CONTROLLER_PAK_BYTES
    );
    assert_eq!(
        &session.controller_pak(0).unwrap()[0x0020..0x0040],
        &[0x11; 32]
    );
    assert_eq!(
        &session.controller_pak(0).unwrap()
            [CONTROLLER_PAK_BYTES + 0x0020..CONTROLLER_PAK_BYTES + 0x0040],
        &[0x22; 32]
    );
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(
        session.controller_pak(0).unwrap().len(),
        2 * CONTROLLER_PAK_BYTES
    );
}

#[test]
fn the_declarations_name_every_save_memory() {
    for (at, decl) in SAVES.iter().enumerate() {
        assert_eq!(decl.validate(), Ok(()), "{at}");
    }
    assert_eq!(cartridge_medium(SaveKind::None), None);
    for (kind, key) in [
        (SaveKind::Eeprom4k, "eeprom"),
        (SaveKind::Eeprom16k, "eeprom"),
        (SaveKind::Sram, "sram"),
        (SaveKind::SramBanked, "sram"),
        (SaveKind::Flash(FlashModel::default()), "flash"),
    ] {
        let decl = SAVES[usize::from(cartridge_medium(kind).unwrap().decl)];
        assert_eq!(decl.key, key);
        let SaveSize::ByContent { most } = decl.size else {
            panic!("{key}");
        };
        assert!(kind.bytes() <= most as usize);
    }
    assert_eq!(
        SAVES[usize::from(card_medium(0).decl)].key,
        "controller-pak"
    );
}

#[test]
fn every_option_shows_its_default_on_a_new_console() {
    let session = session();
    let keys: Vec<_> = session
        .schema()
        .iter()
        .map(|row| row.key.as_str())
        .collect();
    assert_eq!(keys, OPTION_KEYS);
    for row in session.schema() {
        assert_eq!(session.value(&row.key), Some(&*row.default), "{}", row.key);
        assert!(row.values.iter().any(|value| value.key == row.default));
    }
    let mut fitting = Fitting::default();
    for (key, value) in [
        (N64_STANDARD_KEY, "mpal"),
        (N64_EXPANSION_PAK_KEY, "off"),
        (N64_SAVE_KEY, "flash"),
        (N64_SAVE_KEY, "tape"),
        (N64_PORT_KEYS[0], "nothing"),
    ] {
        fitting.set(key, value);
    }
    let expected = Fitting {
        standard: Some(Standard::Mpal),
        expansion_pak: false,
        save: Some(SaveKind::Flash(FlashModel::Mx29L1101A)),
    };
    assert_eq!(fitting, expected);
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session();
    let kind = device(PORT, 1 << 3, [40, 0]);
    event(&mut session, kind).unwrap();
    run(&mut session);
    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, device(PORT, 0, [0; 2])).unwrap();
    let after = run(&mut session);
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    assert_eq!(session.device_state(PORT).unwrap().actions, 1 << 3);
    event(&mut session, device(PORT, 0, [0; 2])).unwrap();
    let again = run(&mut session);
    assert_eq!(session.state_hash().unwrap(), changed);
    assert!(again.0 == after.0 && again.1.frames == after.1.frames);

    // A damaged file leaves the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert_eq!(session.state_hash().unwrap(), changed);
}

#[test]
fn only_files_can_migrate_from_the_previous_timing_epoch() {
    use top_state::{Scratch, Stateful, Synced};

    let launch = || boot(Program(Vec::new()).cartridge());
    let machine = Machine::new(launch().launch).unwrap();
    let mut identity = machine.identity();
    identity.behaviour_epoch = 1;
    identity.fingerprint = machine.prior_file_fingerprint(1).unwrap();
    let mut old = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    old.set_cut(top_time::Time::n64(0));
    let mut scratch = Scratch::new(old.sys.scalars());
    let bytes = old.sys.config().with_file_identity(|id| {
        let prior = file::Identity { release: 1, ..*id };
        let (bound, _) = file::buffer_requirements(&old, &prior, &mut scratch).unwrap();
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = file::encode(&old, &prior, &mut bytes[MAGIC.len()..], &mut scratch).unwrap();
        bytes.truncate(MAGIC.len() + len);
        bytes
    });

    let mut session = N64Session::boot(launch(), NonZeroU64::MIN, &Serial).unwrap();
    let before = session.state_hash().unwrap();
    for context in [StateContext::SameBinary, StateContext::SameInstance] {
        assert_eq!(
            session.load_bytes(context, &bytes),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.state_hash().unwrap(), before);
    }
    session.load_bytes(StateContext::File, &bytes).unwrap();
    let current = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(file::image_epoch(&current[MAGIC.len()..]).unwrap(), 2);
}

/// The boot ROM is a program of our own.
#[test]
fn both_boot_paths_have_a_reset_button() {
    let mut without = session();
    assert_eq!(without.controls(DevicePath::CONSOLE), Some(&CONSOLE));
    let press = device(DevicePath::CONSOLE, 1 << 16, [0; 2]);
    event(&mut without, press).unwrap();
    assert_eq!(
        without.device_state(DevicePath::CONSOLE).unwrap().actions,
        1 << 16
    );
    without.reset(ResetKind::Soft).unwrap();
    assert_eq!(
        without.device_state(DevicePath::CONSOLE).unwrap().actions,
        0
    );
    run(&mut without);
    without.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(without.cut().edge, 0);
    assert!(without.retained_picture().is_none());

    let mut with = boot(Program(Vec::new()).cartridge());
    with.launch.boot = Boot::Rom(Box::new([0; 1984]));
    let mut session = N64Session::boot(with, NonZeroU64::MIN, &Serial).unwrap();
    assert_eq!(session.controls(DevicePath::CONSOLE), Some(&CONSOLE));
    let press = device(DevicePath::CONSOLE, 1 << 16, [0; 2]);
    event(&mut session, press).unwrap();
    let state = session.device_state(DevicePath::CONSOLE).unwrap();
    assert_eq!(state.actions, 1 << 16);
    session.reset(ResetKind::Soft).unwrap();
    let state = session.device_state(DevicePath::CONSOLE).unwrap();
    assert_eq!(state.actions, 0);
}

fn transfer_insert(unit: u8, image: [u8; 32]) -> HostEventKind {
    HostEventKind::Insert {
        path: SOCKET,
        device: N64_TRANSFER_PAK,
        medium: [unit; 32],
        image,
        protected: false,
        away: 0,
    }
}

fn transfer_image(session: &mut N64Session, marker: u8) -> [u8; 32] {
    let mut rom = vec![0; 0x8000];
    rom[0x147] = 9; // ROM, RAM and battery
    rom[0x149] = 2; // 8 KiB
    rom[0x150] = marker;
    let bytes = transfer_first_image(session.saves(), 0, rom.into()).unwrap();
    assert_eq!(bytes.len(), 32 + 8192);
    session.saves().shelve(bytes.into())
}

#[test]
fn transfer_pak_rejects_missing_images_and_other_units_atomically() {
    let mut session = session();
    run(&mut session);
    let first = transfer_image(&mut session, 1);
    // The port's own Controller Pak still occupies the socket.
    assert_eq!(
        event(&mut session, transfer_insert(1, first)),
        Err(EventError::Refused)
    );
    plug(&mut session, 0, "controller").unwrap();
    let empty = session.save_bytes(StateContext::File).unwrap();
    let before = session.state_hash().unwrap();
    let short = session.saves().shelve(vec![0; 31].into());
    let missing_rom = session.saves().shelve(vec![0; 32].into());
    for image in [[0; 32], short, missing_rom] {
        assert_eq!(
            event(&mut session, transfer_insert(1, image)),
            Err(EventError::Refused)
        );
        assert_eq!(session.state_hash().unwrap(), before);
        assert_eq!(session.saves().unit(transfer_medium(0)), None);
    }
    event(&mut session, transfer_insert(1, first)).unwrap();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let fitted = session.state_hash().unwrap();
    assert_eq!(
        session.load_bytes(StateContext::File, &empty),
        Err(StateError::OtherUnit {
            at: SOCKET,
            unit: None
        })
    );
    assert_eq!(session.state_hash().unwrap(), fitted);
    plug(&mut session, 0, "rumble-pak").unwrap();
    assert_eq!(session.saves().unit(transfer_medium(0)), None);
    plug(&mut session, 0, "controller").unwrap();
    event(&mut session, transfer_insert(2, first)).unwrap();
    let other = session.state_hash().unwrap();
    assert_ne!(other, fitted);
    assert_eq!(
        session.load_bytes(StateContext::File, &saved),
        Err(StateError::OtherUnit {
            at: SOCKET,
            unit: Some([1; 32])
        })
    );
    assert_eq!(session.state_hash().unwrap(), other);
    session.set_device(0, N64_NOTHING).unwrap();
    assert_eq!(session.saves().unit(transfer_medium(0)), None);
}

fn transfer_writer() -> (N64Session, [u8; 32]) {
    fn write(word: u16, value: u8) -> [u8; 64] {
        let [high, low] = word.to_be_bytes();
        let mut bytes = [value; 38];
        bytes[..5].copy_from_slice(&[35, 1, 3, high, low]);
        frame(&bytes)
    }
    let program = joybus_program(&[
        frame(&[1, 3, 0, 0, 0, 0]),
        write(0x8001, 0x84), // power
        write(0xb010, 1),    // access
        write(0xa00c, 2),    // GB 0x8000..0xbfff
        write(0xe016, 0x5a), // GB 0xa000
    ]);
    let mut session = N64Session::boot(boot(program), NonZeroU64::MIN, &Serial).unwrap();
    plug(&mut session, 0, "controller").unwrap();
    let first = transfer_image(&mut session, 7);
    event(&mut session, transfer_insert(3, first)).unwrap();
    (session, first)
}

#[test]
fn n64_rewind_keeps_speculative_transfer_writes_private_across_power_and_removal() {
    let (mut session, first) = transfer_writer();
    assert!(session.configure_rewind(REWIND_BYTES, 4));
    speculate(&mut session);
    let cart = session
        .system()
        .machine()
        .transfer_pak_cartridge(SOCKET)
        .unwrap();
    assert_eq!(&cart.ram_bytes()[..32], &[0x5a; 32]);
    session.reset(ResetKind::PowerOn).unwrap();
    run(&mut session);
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind_storage().0, 0);
    plug(&mut session, 0, "controller").unwrap();
    assert_eq!(session.saves().waiting().count(), 0);
    event(&mut session, transfer_insert(3, first)).unwrap();
}

#[test]
fn transfer_pak_writes_survive_power_and_reinsertion_and_replay() {
    let (mut session, first) = transfer_writer();
    let id = transfer_medium(0);
    let before = session.save_bytes(StateContext::File).unwrap();
    run(&mut session);
    let after = session.state_hash().unwrap();
    let written = session.save_bytes(StateContext::File).unwrap();
    let newest = session.saves().image(id).unwrap().to_vec();
    assert_eq!(&newest[32..64], &[0x5a; 32]);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.socket_device(SOCKET), Some(N64_TRANSFER_PAK));
    assert_eq!(session.saves().unit(id), Some([3; 32]));
    let cart = session
        .system()
        .machine()
        .transfer_pak_cartridge(SOCKET)
        .unwrap();
    assert_eq!(&cart.ram_bytes()[..32], &[0x5a; 32]);
    session.load_bytes(StateContext::File, &written).unwrap();
    assert_eq!(session.state_hash().unwrap(), after);
    event(
        &mut session,
        HostEventKind::Attach {
            path: SOCKET,
            device: N64_NO_PAK,
        },
    )
    .unwrap();
    assert_eq!(session.saves().unit(id), None);
    assert!(
        session
            .saves()
            .waiting()
            .any(|w| w.out && w.key == SaveKey::Unit([3; 32]))
    );
    assert_eq!(
        event(&mut session, transfer_insert(3, first)),
        Err(EventError::Refused)
    );
    let image = session.saves().shelve(newest.into());
    event(&mut session, transfer_insert(3, image)).unwrap();
    session.load_bytes(StateContext::File, &before).unwrap();
    assert!(session.saves().detached(id).is_some());
    run(&mut session);
    assert_eq!(session.state_hash().unwrap(), after);
}

#[test]
fn debugger_reports_the_unanswered_request_and_its_instruction() {
    use top_host_api::{N64Request, N64Stop, N64StopCause};

    let mut program = Program(Vec::new());
    program.load(T1, 0xa490_1234);
    program.0.push(0x8d28_0000); // LW t0, 0(t1)
    let mut session =
        N64Session::boot(boot(program.cartridge()), NonZeroU64::MIN, &Serial).unwrap();
    assert!(session.caps().probe);
    assert_eq!(session.probe().unwrap().n64_ext().unwrap().n64_stop(), None);
    session.run_field(NO_VIDEO).unwrap();
    let expected = N64Stop {
        program_counter: 0xffff_ffff_a400_0048,
        cause: N64StopCause::Request {
            kind: N64Request::Read,
            address: 0x0490_1234,
        },
    };
    let probe = session.probe().unwrap();
    assert_eq!(probe.n64_ext_mut().unwrap().n64_stop(), Some(expected));
    let source = probe.cpus()[0].source;
    assert_eq!(probe.location(source).unwrap().pc, 0xa400_0048);
    let registers = probe.registers(source).unwrap();
    assert!(
        registers
            .iter()
            .any(|r| r.name == "STOP_READ" && r.value == 0x0490_1234)
    );
    assert!(
        registers
            .iter()
            .any(|r| r.name == "PC" && r.value == expected.program_counter)
    );

    let saved = session.save_bytes(StateContext::File).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.probe().unwrap().n64_ext().unwrap().n64_stop(), None);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(
        session.probe().unwrap().n64_ext().unwrap().n64_stop(),
        Some(expected)
    );
}

#[test]
fn debugger_reports_the_unsupported_word_at_its_pc() {
    use top_host_api::{N64Stop, N64StopCause};

    let mut program = Program(Vec::new());
    program.load(T0, 0x7400_0000); // Enable coprocessor 2.
    program.0.extend([0x4088_6000, 0x4808_0000]); // MTC0 t0, Status; MFC2 t0, $0
    let mut session =
        N64Session::boot(boot(program.cartridge()), NonZeroU64::MIN, &Serial).unwrap();
    session.run_field(NO_VIDEO).unwrap();
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.n64_ext().unwrap().n64_stop(),
        Some(N64Stop {
            program_counter: 0xffff_ffff_a400_004c,
            cause: N64StopCause::Instruction(0x4808_0000),
        })
    );
    let location = probe.location(probe.cpus()[0].source).unwrap();
    assert!(location.complete);
    assert_eq!(location.bytes, [0x48, 8, 0, 0]);
}

#[test]
fn debugger_reports_the_pif_failure_at_the_frozen_pc() {
    use top_host_api::{N64Stop, N64StopCause};

    // Ask the PIF to compare a blank checksum. Fetching the next word
    // from the boot ROM waits for that write to finish.
    let mut program = Program(Vec::new());
    program.store(0x1fc0_07fc, 0x70);
    let mut rom = Box::new([0; 1984]);
    for (bytes, word) in rom.chunks_exact_mut(4).zip(program.0) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let mut start = boot(Program(Vec::new()).cartridge());
    start.launch.boot = Boot::Rom(rom);
    let mut session = N64Session::boot(start, NonZeroU64::MIN, &Serial).unwrap();
    session.run_field(NO_VIDEO).unwrap();
    assert_eq!(
        session.probe().unwrap().n64_ext().unwrap().n64_stop(),
        Some(N64Stop {
            program_counter: 0xffff_ffff_bfc0_0014,
            cause: N64StopCause::PifWrongBootCode,
        })
    );
}

#[test]
fn debugger_reads_all_rcp_interfaces_without_changing_the_machine() {
    let mut program = Program(Vec::new());
    program.store(0x0430_000c, 2);
    program.store(0x0440_0008, 320);
    program.store(0x0450_0010, 0x1234);
    program.store(0x0460_0000, 0x4243);
    program.store(0x0470_000c, 0x14);
    program.store(0x0480_0000, 0x123f);
    program.store(0x0408_0000, 0x580);
    program.store(0x0410_0000, 0x9876);
    let mut session =
        N64Session::boot(boot(program.cartridge()), NonZeroU64::MIN, &Serial).unwrap();
    session.run_field(NO_VIDEO).unwrap();
    let before = session.state_hash().unwrap();
    let cut = session.cut();
    let cycles = cut.edge / timebase(session.standard()).rcp_clock();
    let probe = session.probe().unwrap();
    let ext = probe.n64_ext().unwrap();
    assert_eq!(ext.n64_stop(), None);
    let registers = ext.n64_rcp_registers();
    assert_eq!(registers, ext.n64_rcp_registers());
    for (name, value) in [
        ("MI_INTR_MASK", 1),
        ("VI_WIDTH", 320),
        ("AI_DACRATE", 0x1234),
        ("PI_DRAM_ADDR", 0x4242),
        ("RI_SELECT", 0x14),
        ("SI_DRAM_ADDR", 0x1238),
        ("SP_PC", 0x580),
        ("SP_SEMAPHORE", 0),
        ("DP_START", 0x9870),
        ("DP_CLOCK", cycles & 0x00ff_ffff),
    ] {
        let reg = registers.iter().find(|r| r.name == name).unwrap();
        assert_eq!((reg.value, reg.bits), (value, 32), "{name}");
    }
    let panel = probe.registers(probe.cpus()[0].source).unwrap();
    assert!(panel.ends_with(&registers));
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), before);
}

const REWIND_BYTES: usize = 32 * 1024 * 1024;

#[test]
fn n64_rewind_restores_a_field_and_replays_its_successor() {
    let mut session = session();
    assert!(session.configure_rewind(REWIND_BYTES, 10));
    let initial = session.state_hash().unwrap();
    // Two fields with no driver capture keep only the opening cut.
    run(&mut session);
    run(&mut session);
    assert_eq!(session.rewind_storage().0, 1);
    assert!(session.recovery.is_none());
    event(&mut session, device(PORT, 1, [12, -20])).unwrap();
    run(&mut session);
    let at = session.cut();
    let hash = session.state_hash().unwrap();
    let pixels = session.retained_picture().unwrap().pixels.to_vec();
    assert!(pixels.iter().any(|&byte| byte != 0));
    let capture = session.capture_rewind().unwrap().unwrap();
    assert_eq!(capture.counters().picture_bytes, 0);
    assert_eq!(capture.counters().deltas, 1);
    assert!(session.accept_rewind(capture.compress().unwrap()));
    assert!(session.capture_rewind().unwrap().is_none());

    event(&mut session, device(PORT, 0, [0; 2])).unwrap();
    let (picture, sound) = run(&mut session);
    let digests = session.digests().unwrap();
    let later = session.state_hash().unwrap();
    let late = session
        .capture_rewind()
        .unwrap()
        .unwrap()
        .compress()
        .unwrap();
    assert_eq!(session.rewind_available(), 2);
    session.rewind(1).unwrap();
    assert_eq!(session.cut(), at);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.device_state(PORT).unwrap().actions, 1);
    assert!(session.digests().is_none());
    let preview = session.retained_picture().unwrap();
    assert!(preview.pixels.iter().eq(&pixels), "redrawn field differs");
    assert_eq!(preview.field.unwrap().end, at);

    event(&mut session, device(PORT, 0, [0; 2])).unwrap();
    let again = run(&mut session);
    assert!(again.0 == picture && again.1.frames == sound.frames);
    assert_eq!(again.1.first, sound.first);
    assert_eq!(session.digests(), Some(digests));
    assert_eq!(session.state_hash().unwrap(), later);
    let branch = session.capture_rewind().unwrap().unwrap();
    assert_eq!(branch.counters().full, 1);
    assert!(!session.accept_rewind(late));
    session.rewind(1).unwrap();
    session.rewind(1).unwrap();
    assert_eq!(session.state_hash().unwrap(), initial);
    assert!(session.retained_picture().is_none());
}

#[test]
fn n64_rewind_obeys_live_limits_load_and_power_cycle() {
    let mut session = session();
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind(1), Err(StateError::Invalid));
    assert!(!session.configure_rewind(REWIND_BYTES, 0));
    assert!(!session.configure_rewind(4 * 1024 * 1024, 4));
    // RDRAM and the ninth bits fit, but the erased EEPROM also takes a page.
    assert!(!session.configure_rewind(4 * 1024 * 1024 + 512 * 1024 + 1, 4));
    assert!(session.configure_rewind(REWIND_BYTES, 4));
    for _ in 0..3 {
        run(&mut session);
        session.capture_rewind().unwrap().unwrap();
    }
    assert_eq!(session.rewind_available(), 3);
    let image = session.save_bytes(StateContext::SameInstance).unwrap();
    assert!(session.configure_rewind(REWIND_BYTES, 1));
    assert_eq!(session.rewind_available(), 1);
    assert!(session.configure_rewind(REWIND_BYTES, 4));
    assert_eq!(session.rewind(2), Err(StateError::Invalid));
    assert!(session.load_bytes(StateContext::File, &[]).is_err());
    assert_eq!(session.rewind_available(), 1);
    session
        .load_bytes(StateContext::SameInstance, &image)
        .unwrap();
    assert_eq!(session.rewind_storage().0, 0);
    run(&mut session);
    assert_eq!(session.rewind_available(), 1);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.rewind_storage().0, 0);
    run(&mut session);
    assert_eq!(session.rewind_available(), 1);
    assert!(!session.configure_rewind(1, 4));
    assert_eq!(session.rewind_storage(), (0, 0, false));
}

#[test]
fn n64_rewind_confirms_restored_saves_and_excludes_speculation() {
    let mut session = session();
    let id = cartridge_medium(SaveKind::Eeprom4k).unwrap();
    let original = session.cartridge_save().to_vec();
    assert!(session.configure_rewind(REWIND_BYTES, 4));
    session.capture_rewind().unwrap().unwrap();
    session
        .system
        .n64_set_save(&vec![7; original.len()])
        .unwrap();
    run(&mut session);
    assert_eq!(session.saves().image(id).unwrap()[0], 7);
    session.capture_rewind().unwrap().unwrap();
    speculate(&mut session);
    assert!(session.capture_rewind().unwrap().is_none());
    assert!(session.recovery.is_some());
    session
        .system
        .n64_set_save(&vec![9; original.len()])
        .unwrap();
    run(&mut session);
    assert_eq!(session.saves().image(id).unwrap()[0], 7);
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind_storage().0, 2);
    session.rewind(2).unwrap();
    assert_eq!(session.cartridge_save(), original);
    assert_eq!(session.saves().image(id).unwrap(), original);
    assert_eq!(session.saves().detached(id), None);
    run(&mut session);
    assert!(session.capture_rewind().unwrap().is_some());
}

#[test]
fn n64_rewind_ends_only_on_successful_save_unit_changes() {
    let mut session = session();
    assert!(session.configure_rewind(REWIND_BYTES, 4));
    run(&mut session);
    plug(&mut session, 0, "controller-pak").unwrap();
    assert_eq!(session.rewind_available(), 1);
    plug(&mut session, 0, "controller").unwrap();
    assert_eq!(session.rewind_available(), 0);
    run(&mut session);
    assert!(event(&mut session, transfer_insert(1, [0; 32])).is_err());
    assert_eq!(session.rewind_available(), 1);
    let image = transfer_image(&mut session, 2);
    event(&mut session, transfer_insert(1, image)).unwrap();
    assert_eq!(session.rewind_available(), 0);
    run(&mut session);
    assert_eq!(session.rewind_available(), 1);
    session.set_device(0, N64_NOTHING).unwrap();
    assert_eq!(session.rewind_available(), 0);
}
