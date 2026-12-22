// SPDX-License-Identifier: MPL-2.0
//! Controller fixtures: port-level protocol sequences and a synthetic `HuCard`
//! that scans the socket while the machine is saved and replayed.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_huc6280::Read;
use top_state::StateHash;
use top_time::{PceTimebase as Grid, Time};

use super::{
    PceButtons, PceController, PceDevice, PceDeviceInput, PcePad3Switch, PcePad6Mode, PceTurbo,
    mouse::RELATCH,
    port::{PortEvent, PortState},
};
use crate::{
    Play, RunOutcome, System,
    pce::{Pce, PceError, PceHostInput, PceProfile},
};

/// A socket with its events applied at once, and a tick that advances past
/// nothing unless a test moves it.
struct Bench {
    port: PortState,
    at: u64,
}

impl Bench {
    fn new(controller: PceController) -> Self {
        Self {
            port: PortState::new(controller),
            at: 0,
        }
    }

    fn input(&mut self, slot: u8, input: PceDeviceInput) {
        self.port.push(PortEvent::new(self.at, 0, slot, input));
        self.port.admit();
    }

    fn hold(&mut self, slot: u8, buttons: u16) {
        self.input(slot, PceDeviceInput::Buttons(PceButtons(buttons)));
    }

    fn write(&mut self, pins: u8) {
        self.at += 100;
        self.port.write(pins, self.at);
    }

    fn read(&mut self, pins: u8) -> u8 {
        self.write(pins);
        self.port.nibble()
    }

    /// The scan of note 10: directions after `01 03 01`, buttons after `00`.
    fn scan(&mut self) -> [u8; 2] {
        self.write(1);
        self.write(3);
        [self.read(1), self.read(0)]
    }

    /// `n` children of a tap, one `01/read/00/read` pair each.
    fn tap_scan(&mut self, n: usize) -> Vec<[u8; 2]> {
        self.write(1);
        self.write(3);
        (0..n).map(|_| [self.read(1), self.read(0)]).collect()
    }
}

#[test]
fn tap_selects_five_children_in_order_then_reads_f() {
    let pads = [PceDevice::Pad; 5];
    let mut bench = Bench::new(PceController::TurboTap(pads));
    let held = [
        PceButtons::I,
        PceButtons::II,
        PceButtons::SELECT,
        PceButtons::RUN,
        PceButtons::UP,
    ];
    for (slot, buttons) in (0..).zip(held) {
        bench.hold(slot, buttons);
    }
    // Nothing is selected before the first qualifying CLR rise.
    assert_eq!(bench.read(1), 15);
    let expected = [[15, 14], [15, 13], [15, 11], [15, 7], [14, 15]];
    let mut scan = expected.to_vec();
    scan.extend([[15, 15]; 2]);
    assert_eq!(bench.tap_scan(7), scan);
    // Writing 01 straight after 03 keeps the selection, and a new scan
    // restarts at child 1.
    assert_eq!(bench.tap_scan(1), expected[..1]);
    assert_eq!(bench.read(2), 0);
    assert_eq!(bench.port.selected, 1);
}

#[test]
fn tap_reads_f_for_an_empty_socket_and_drives_the_others_idle() {
    let mut children = [PceDevice::Empty; 5];
    children[1] = PceDevice::Pad;
    let mut bench = Bench::new(PceController::TurboTap(children));
    bench.hold(1, PceButtons::I);
    assert_eq!(bench.tap_scan(3), [[15, 15], [15, 14], [15, 15]]);
    assert_eq!(bench.port.slots[1].lines, 3);
}

#[test]
fn a_pad_refuses_buttons_it_does_not_have() {
    for (controller, missing) in [
        (PceController::Digital, PceButtons::III),
        (PceController::Socket(PceDevice::Pad), PceButtons::III),
        (PceController::Socket(PceDevice::AvenuePad3), PceButtons::IV),
    ] {
        let mut sys = machine(controller);
        refused(&mut sys, PceHostInput::Pad(PceButtons(missing)));
    }
}

#[test]
fn avenue_pad3_wires_iii_to_select_or_run() {
    let mut bench = Bench::new(PceController::Socket(PceDevice::AvenuePad3));
    bench.hold(0, PceButtons::III);
    assert_eq!(bench.scan(), [15, !4 & 15]);
    bench.input(0, PceDeviceInput::Pad3Switch(PcePad3Switch::Run));
    assert_eq!(bench.scan(), [15, !8 & 15]);
    // Both pressed clear the same bit. The wire protocol stays two-button.
    bench.hold(0, PceButtons::III | PceButtons::RUN);
    assert_eq!(bench.scan(), [15, !8 & 15]);
    assert_eq!(bench.scan(), [15, !8 & 15]);
}

#[test]
fn avenue_pad6_alternates_the_extra_scan_and_has_a_two_button_setting() {
    let mut bench = Bench::new(PceController::Socket(PceDevice::AvenuePad6));
    bench.hold(
        0,
        PceButtons::UP | PceButtons::I | PceButtons::III | PceButtons::VI,
    );
    let normal = [14, 14];
    assert_eq!([bench.scan(), bench.scan()], [normal; 2]);
    assert_eq!(bench.read(2), 0);

    bench.input(0, PceDeviceInput::Pad6Mode(PcePad6Mode::SixButton));
    bench.write(0);
    // III is D0 and VI is D3. The first pulse after power is the extra one.
    let extra = [0, !9 & 15];
    assert_eq!(
        [bench.scan(), bench.scan(), bench.scan()],
        [extra, normal, extra]
    );
    assert_eq!(bench.read(2), 15);
}

#[test]
fn turbo_gates_i_and_ii_by_clr_pulses() {
    let mut bench = Bench::new(PceController::Socket(PceDevice::Pad));
    bench.hold(0, PceButtons::I | PceButtons::II);
    bench.input(
        0,
        PceDeviceInput::Turbo {
            one: PceTurbo::Fast,
            two: PceTurbo::Slow,
        },
    );
    let buttons: Vec<u8> = (0..8).map(|_| bench.scan()[1]).collect();
    // The counter steps before each read: 1, 2 … 7, 0.
    let expected: Vec<u8> = (1..=8_u8)
        .map(|count| {
            let count = count & 7;
            let one = u8::from(count & 2 != 0);
            let two = u8::from(count & 4 != 0) << 1;
            0b1100 | one | two
        })
        .collect();
    assert_eq!(buttons, expected);
}

#[test]
fn turbo_counts_at_a_pad_behind_the_tap() {
    let mut children = [PceDevice::Empty; 5];
    children[0] = PceDevice::Pad;
    let mut bench = Bench::new(PceController::TurboTap(children));
    bench.input(
        0,
        PceDeviceInput::Turbo {
            one: PceTurbo::Fast,
            two: PceTurbo::Off,
        },
    );
    // Leaving reset the tap drives 03 to the child, its first rise. After
    // that each scan delivers one rise, at deselection.
    for count in 2..=6 {
        bench.tap_scan(5);
        assert_eq!(bench.port.slots[0].counter, count);
    }
}

fn motion(bench: &mut Bench, dx: i16, dy: i16, buttons: u8) {
    bench.input(0, PceDeviceInput::Mouse { dx, dy, buttons });
}

/// Four motion nibbles, one CLR pulse each, as X and Y wire bytes.
fn packet(bench: &mut Bench) -> [u8; 2] {
    let nibbles: [u8; 4] = core::array::from_fn(|_| {
        bench.write(3);
        bench.read(1)
    });
    [nibbles[0] << 4 | nibbles[1], nibbles[2] << 4 | nibbles[3]]
}

#[test]
fn mouse_sends_negated_deltas_and_keeps_the_overflow() {
    let mut bench = Bench::new(PceController::Socket(PceDevice::Mouse));
    motion(&mut bench, 5, -3, 1);
    // The first rise latches at once.
    assert_eq!(packet(&mut bench), [(-5_i8).to_le_bytes()[0], 3]);
    // Further pulses of the same packet read zero, and SEL low is live.
    bench.write(3);
    assert_eq!(bench.read(1), 0);
    assert_eq!(bench.read(0), 0x0e);
    assert_eq!(bench.read(2), 0x0e);
    // Repeated reads and SEL changes advance nothing.
    assert_eq!(bench.read(1), 0);

    motion(&mut bench, 300, -200, 2);
    let expected = [
        [(-127_i8).to_le_bytes()[0], 127],
        [(-127_i8).to_le_bytes()[0], 73],
        [(-46_i8).to_le_bytes()[0], 0],
    ];
    for wire in expected {
        bench.at += RELATCH;
        assert_eq!(packet(&mut bench), wire);
    }
    assert_eq!(bench.read(0), 0x0d);
}

#[test]
fn mouse_relatches_only_after_the_timeout() {
    let mut bench = Bench::new(PceController::Socket(PceDevice::Mouse));
    bench.port.write(2, 0);
    motion(&mut bench, -0x12, 0, 0);
    bench.port.write(0, 1);
    bench.port.write(3, RELATCH);
    assert_eq!(bench.port.slots[0].nibble, 1);
    bench.port.write(0, RELATCH + 1);
    bench.port.write(3, RELATCH + 1);
    assert_eq!(bench.port.slots[0].nibble, 0);
    assert_eq!(bench.port.nibble(), 1);
}

#[test]
fn board_reset_clears_protocol_state_and_keeps_physical_controls() {
    let mut bench = Bench::new(PceController::TurboTap([PceDevice::Mouse; 5]));
    motion(&mut bench, 9, 9, 3);
    bench.tap_scan(2);
    bench.port.reset();
    assert_eq!((bench.port.pins, bench.port.selected), (0, 0));
    let slot = &bench.port.slots[0];
    assert_eq!((slot.motion_x, slot.packet, slot.latched), (0, 0, None));
    assert_eq!(slot.pressed, 3);
}

const MASTER: u64 = Grid::MASTER;

/// Scan the socket forever into work RAM: `01 03`, then ten
/// `01/read/00/read` pairs at `$2000`.
fn rom() -> [u8; 8192] {
    let code = [
        0xa9, 0xf8, 0x53, 0x02, // WRAM in MPR1
        0xa9, 0xff, 0x53, 0x04, // I/O in MPR2
        0xa2, 0x00, // $E008: LDX #0
        0xa9, 0x01, 0x8d, 0x00, 0x50, // SEL
        0xa9, 0x03, 0x8d, 0x00, 0x50, // CLR
        0xa9, 0x01, 0x8d, 0x00, 0x50, // $E014
        0xad, 0x00, 0x50, 0x9d, 0x00, 0x20, 0xe8, // directions
        0xa9, 0x00, 0x8d, 0x00, 0x50, //
        0xad, 0x00, 0x50, 0x9d, 0x00, 0x20, 0xe8, // buttons
        0xe0, 0x14, 0xd0, 0xe4, // CPX #20, BNE $E014
        0x4c, 0x08, 0xe0, // JMP $E008
    ];
    let mut rom = [0; 8192];
    rom[..code.len()].copy_from_slice(&code);
    rom[8190..].copy_from_slice(&0xe000_u16.to_le_bytes());
    rom
}

fn machine(controller: PceController) -> System<Pce> {
    let profile = PceProfile {
        controller,
        ..PceProfile::default()
    };
    System::new_pce(profile, &rom(), NonZeroU64::MIN).unwrap()
}

fn mixed() -> PceController {
    PceController::TurboTap([
        PceDevice::Pad,
        PceDevice::Mouse,
        PceDevice::AvenuePad6,
        PceDevice::AvenuePad3,
        PceDevice::Empty,
    ])
}

/// Queue changes on both sides of the save cut, two of them in one tick.
fn drive(sys: &mut System<Pce>) {
    let early = [
        (0, PceDeviceInput::Buttons(PceButtons(PceButtons::LEFT))),
        (
            1,
            PceDeviceInput::Mouse {
                dx: 40,
                dy: -2,
                buttons: 1,
            },
        ),
        (2, PceDeviceInput::Pad6Mode(PcePad6Mode::SixButton)),
        (2, PceDeviceInput::Buttons(PceButtons(PceButtons::IV))),
        (3, PceDeviceInput::Buttons(PceButtons(PceButtons::III))),
    ];
    for (slot, input) in early {
        sys.pce_input(None, PceHostInput::Device { slot, input })
            .unwrap();
    }
    sys.pce_input(
        Some(Time::pce(4000 * MASTER)),
        PceHostInput::Pad(PceButtons(PceButtons::LEFT | PceButtons::RUN)),
    )
    .unwrap();
}

fn root(sys: &mut System<Pce>) -> StateHash {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn run(sys: &mut System<Pce>, to: Time) {
    assert_eq!(sys.run_pce(&mut Play, to, &mut ()), RunOutcome::Reached(to));
}

fn scanned(sys: &System<Pce>) -> [u8; 20] {
    core::array::from_fn(|offset| {
        match sys
            .pce_peek_physical(0x1f_0000 + u32::try_from(offset).unwrap())
            .value
        {
            Read::Driven(value) | Read::OpenBus(value) => value,
        }
    })
}

#[test]
fn save_and_replay_in_the_middle_of_a_tap_transfer() {
    let end = Time::pce(20_000 * MASTER);
    let mut straight = machine(mixed());
    drive(&mut straight);
    run(&mut straight, end);
    let expected = (root(&mut straight), scanned(&straight));
    assert_eq!(expected.1[..2], [0xf7, 0xf7], "child 1: Left and Run");

    let mut split = machine(mixed());
    drive(&mut split);
    let mut cut = Time::pce(2000 * MASTER);
    run(&mut split, cut);
    while !matches!(split.pce_controllers().tap, Some(2..=4)) {
        cut = Time::pce(cut.edge + 12 * MASTER);
        assert!(cut.edge < 4000 * MASTER, "no child selected before the cut");
        run(&mut split, cut);
    }
    let at_cut = (root(&mut split), split.pce_controllers());
    let mut checkpoint = split.slot();
    split.save(&mut checkpoint).unwrap();
    let mut tools = split.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = split.pce_save_file(&mut file, &mut tools).unwrap();
    let mut scratch = split.state_scratch();
    let mut image = vec![0; split.pce_positional_len()];
    split.pce_encode(&mut image, &mut scratch).unwrap();

    let mut from_file = machine(mixed());
    from_file.pce_load_file(&file[..len], &mut tools).unwrap();
    let mut from_image = machine(mixed());
    from_image.pce_decode(&image, &mut scratch).unwrap();
    for restored in [&mut from_file, &mut from_image] {
        assert_eq!((root(restored), restored.pce_controllers()), at_cut);
        run(restored, end);
        assert_eq!((root(restored), scanned(restored)), expected);
    }
    run(&mut split, end);
    split.load(&mut checkpoint).unwrap();
    assert_eq!(root(&mut split), at_cut.0);
    run(&mut split, end);
    assert_eq!((root(&mut split), scanned(&split)), expected);

    // Another topology refuses the state.
    let mut foreign = machine(PceController::Socket(PceDevice::Pad));
    assert!(foreign.pce_load_file(&file[..len], &mut tools).is_err());
    let mut digital = machine(PceController::Digital);
    assert!(digital.pce_load_file(&file[..len], &mut tools).is_err());
}

#[test]
fn inputs_the_topology_cannot_take_are_refused_before_queuing() {
    let mouse = PceDeviceInput::Mouse {
        dx: 1,
        dy: 1,
        buttons: 0,
    };
    let mut digital = machine(PceController::Digital);
    let mut socket = machine(PceController::Socket(PceDevice::Mouse));
    let refused = |sys: &mut System<Pce>, input| {
        let before = root(sys);
        assert_eq!(sys.pce_input(None, input), Err(PceError::Device));
        assert_eq!(root(sys), before);
    };
    refused(
        &mut digital,
        PceHostInput::Device {
            slot: 0,
            input: mouse,
        },
    );
    refused(&mut socket, PceHostInput::Pad(PceButtons(PceButtons::I)));
    refused(
        &mut socket,
        PceHostInput::Device {
            slot: 1,
            input: mouse,
        },
    );
    for _ in 0..64 {
        socket
            .pce_input(
                None,
                PceHostInput::Device {
                    slot: 0,
                    input: mouse,
                },
            )
            .unwrap();
    }
    assert_eq!(
        socket.pce_input(None, PceHostInput::Reset),
        Err(PceError::QueueFull)
    );
}
