// SPDX-License-Identifier: MPL-2.0
//! A synthetic `HuCard` that scans the socket while the machine is saved and
//! replayed. The port protocols are tested in `top_pce::input`.

use alloc::vec;
use core::num::NonZeroU64;

use top_huc6280::Read;
use top_state::StateHash;
use top_time::{PceTimebase as Grid, Time};

use crate::{
    Play, RunOutcome, System,
    pce::{
        Pce, PceButtons, PceController, PceDevice, PceDeviceInput, PceError, PceHostInput,
        PcePad6Mode, PceProfile, prelude::*,
    },
};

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

fn refused(sys: &mut System<Pce>, input: PceHostInput) {
    let before = root(sys);
    assert_eq!(sys.pce_input(None, input), Err(PceError::Device));
    assert_eq!(root(sys), before);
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
