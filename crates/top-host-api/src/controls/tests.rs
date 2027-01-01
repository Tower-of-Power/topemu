// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{ControlError, PortDevice};

const fn spec(key: &'static str, kind: ControlKind) -> ControlSpec {
    ControlSpec {
        key,
        label: key,
        kind,
        hint: Hint::None,
    }
}

const fn action(key: &'static str, bit: u8) -> ControlSpec {
    spec(
        key,
        ControlKind::Action {
            bit,
            latching: false,
        },
    )
}

const fn absolute(key: &'static str, slot: u8, low: i32, high: i32, rest: Rest) -> ControlSpec {
    spec(
        key,
        ControlKind::Absolute {
            slot,
            low,
            high,
            rest,
            travel: None,
        },
    )
}

const fn relative(key: &'static str, slot: u8, per_turn: u16) -> ControlSpec {
    spec(key, ControlKind::Relative { slot, per_turn })
}

const fn pointer(key: &'static str, index: u8, surface: Surface) -> ControlSpec {
    spec(
        key,
        ControlKind::Pointer {
            index,
            role: PointerRole::Aim,
            surface,
        },
    )
}

const fn device(controls: &'static [ControlSpec]) -> DeviceControls {
    DeviceControls {
        key: "test-device",
        controls,
        motors: &[RumbleMotor::Strong, RumbleMotor::Weak],
    }
}

/// Every kind; slots 3 to 7 and all bits but 0 and 31 are free.
const EVERY_KIND: DeviceControls = device(&[
    action("fire", 0),
    action("twist", 31),
    absolute("stick-y", 0, 85, -85, Rest::Springs(0)),
    absolute("knob", 1, 10, 65_535, Rest::Stays),
    relative("wheel", 2, 24),
    pointer("aim", 0, Surface::Picture),
    pointer(
        "pen",
        1,
        Surface::Own {
            width: 256,
            height: 192,
        },
    ),
]);

const RESTING: DeviceInput = DeviceInput {
    actions: 0,
    axes: [0, 10, 0, 0, 0, 0, 0, 0],
};

#[test]
fn a_sample_inside_the_declaration_passes() {
    assert_eq!(EVERY_KIND.validate(), Ok(()));
    assert_eq!(EVERY_KIND.check(&RESTING), Ok(()));
    for ends in [[85, 10], [-85, 65_535]] {
        for wheel in [i32::MIN, 0, i32::MAX] {
            let input = DeviceInput {
                actions: 0x8000_0001,
                axes: [ends[0], ends[1], wheel, 0, 0, 0, 0, 0],
            };
            assert_eq!(EVERY_KIND.check(&input), Ok(()), "{input:?}");
        }
    }
}

#[test]
fn a_sample_the_device_cannot_make_is_refused() {
    for bit in 1..31 {
        let input = DeviceInput {
            actions: 1 << bit,
            ..RESTING
        };
        assert_eq!(EVERY_KIND.check(&input), Err(EventError::Refused), "{bit}");
    }
    for (slot, value) in [
        (0, 86),
        (0, -86),
        (1, 9),
        (1, 65_536),
        (3, 1),
        (7, -1),
        (7, i32::MIN),
    ] {
        let mut input = RESTING;
        input.axes[slot] = value;
        assert_eq!(
            EVERY_KIND.check(&input),
            Err(EventError::Refused),
            "slot {slot} at {value}"
        );
    }
    // An all-zero sample is not always a state: this knob starts at 10.
    assert_eq!(
        EVERY_KIND.check(&DeviceInput::default()),
        Err(EventError::Refused)
    );
}

/// Every bound at its last legal value.
const LIMITS: DeviceControls = device(&[
    ControlSpec {
        hint: Hint::Pad(15),
        ..action("a-0", 31)
    },
    absolute("low", 0, 0, 5, Rest::Springs(0)),
    absolute("high", 1, 0, 5, Rest::Springs(5)),
    absolute("low-down", 2, 5, -5, Rest::Springs(5)),
    absolute("high-down", 3, 5, -5, Rest::Springs(-5)),
    relative("last", 7, 1),
]);

#[test]
fn a_declaration_may_use_the_limits() {
    assert_eq!(LIMITS.validate(), Ok(()));
}

#[test]
fn a_bit_past_the_mask_is_refused_without_validation() {
    let input = DeviceInput::default();
    assert_eq!(
        device(const { &[action("a", 32)] }).check(&input),
        Err(EventError::Refused)
    );
    assert_eq!(
        device(const { &[relative("a", 8, 1)] }).check(&input),
        Err(EventError::Refused)
    );
}

const PAD_16: ControlSpec = ControlSpec {
    hint: Hint::Pad(16),
    ..action("a", 0)
};

const STARTS_16: ControlSpec = ControlSpec {
    hint: Hint::Starts(16),
    ..action("a", 0)
};

/// A switch that stays is no button to press.
const STARTS_LATCHING: ControlSpec = ControlSpec {
    kind: ControlKind::Action {
        bit: 0,
        latching: true,
    },
    hint: Hint::Starts(0),
    ..action("a", 0)
};

const FAULTS: &[(&[ControlSpec], DeclarationError)] = &[
    (&[action("", 0)], DeclarationError::Key("")),
    (&[action("12", 0)], DeclarationError::Key("12")),
    (&[action("-", 0)], DeclarationError::Key("-")),
    (&[action("a.b", 0)], DeclarationError::Key("a.b")),
    (&[action("Fire", 0)], DeclarationError::Key("Fire")),
    (
        &[action("vibration", 0)],
        DeclarationError::Key("vibration"),
    ),
    (&[action("layout", 0)], DeclarationError::Key("layout")),
    (&[action("picker", 0)], DeclarationError::Key("picker")),
    (&[action("typing", 0)], DeclarationError::Key("typing")),
    (
        &[action("a", 0), action("a", 1)],
        DeclarationError::DuplicateKey("a"),
    ),
    (&[action("a", 32)], DeclarationError::Limit("a")),
    (
        &[action("a", 3), action("b", 3)],
        DeclarationError::Taken("b"),
    ),
    (&[relative("a", 8, 1)], DeclarationError::Limit("a")),
    (
        &[relative("a", 0, 1), absolute("b", 0, 0, 1, Rest::Stays)],
        DeclarationError::Taken("b"),
    ),
    (&[relative("a", 0, 0)], DeclarationError::Range("a")),
    (
        &[absolute("a", 0, 5, 5, Rest::Stays)],
        DeclarationError::Range("a"),
    ),
    (
        &[absolute("a", 0, 0, 5, Rest::Springs(6))],
        DeclarationError::Range("a"),
    ),
    (
        &[absolute("a", 0, 5, 0, Rest::Springs(-1))],
        DeclarationError::Range("a"),
    ),
    (
        &[pointer("a", 2, Surface::Picture)],
        DeclarationError::Limit("a"),
    ),
    (
        &[
            pointer("a", 1, Surface::Picture),
            pointer("b", 1, Surface::Picture),
        ],
        DeclarationError::Taken("b"),
    ),
];

#[test]
fn a_faulty_declaration_names_its_control() {
    use DeclarationError as E;
    let own = |width, height| Surface::Own { width, height };
    for &(controls, error) in FAULTS {
        assert_eq!(device(controls).validate(), Err(error));
    }
    for surface in [own(0, 1), own(1, 0)] {
        let controls = [pointer("a", 0, surface)];
        let controls = alloc::boxed::Box::leak(alloc::boxed::Box::new(controls));
        assert_eq!(device(controls).validate(), Err(E::Range("a")));
    }
    for (travel, sound) in [(0, Err(E::Range("a"))), (1, Ok(())), (u16::MAX, Ok(()))] {
        let controls = [spec(
            "a",
            ControlKind::Absolute {
                slot: 0,
                low: 0,
                high: 5,
                rest: Rest::Stays,
                travel: Some(travel),
            },
        )];
        let controls = alloc::boxed::Box::leak(alloc::boxed::Box::new(controls));
        assert_eq!(device(controls).validate(), sound);
    }
    assert_eq!(device(&[PAD_16]).validate(), Err(E::Hint("a")));
    assert_eq!(device(&[STARTS_16]).validate(), Err(E::Hint("a")));
    assert_eq!(device(&[STARTS_LATCHING]).validate(), Err(E::Hint("a")));
    assert_eq!(
        device(&[ControlSpec {
            hint: Hint::StartKey,
            ..STARTS_LATCHING
        }])
        .validate(),
        Err(E::Hint("a"))
    );
    let motors = DeviceControls {
        motors: &[RumbleMotor::Weak, RumbleMotor::Weak],
        ..device(&[])
    };
    assert_eq!(motors.validate(), Err(E::DuplicateMotor(RumbleMotor::Weak)));
    let name = DeviceControls {
        key: "Test Device",
        ..device(&[])
    };
    assert_eq!(name.validate(), Err(E::Key("Test Device")));
}

/// A family that implements only the older methods.
struct Older;

impl PortSet for Older {
    fn devices(&self, _: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, _: u32) -> Option<u32> {
        None
    }
    fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
}

/// A device in port 0 and another in the first socket of its unit.
struct Declared;

impl PortSet for Declared {
    fn devices(&self, _: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, _: u32) -> Option<u32> {
        None
    }
    fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        const NESTED: DevicePath = DevicePath {
            port: 0,
            sockets: [1, 0, 0],
        };
        (path == DevicePath::port(0) || path == NESTED).then_some(&EVERY_KIND)
    }
}

#[test]
fn a_family_without_declarations_supports_no_device_event() {
    let cut = Time::md(100);
    let path = DevicePath::port(0);
    assert_eq!(Older.controls(path), None);
    assert_eq!(Older.device_state(path), None);
    assert!(Older.socket_devices(path).is_empty());
    assert_eq!(Older.socket_device(path), None);
    assert_eq!(
        admit_device(&Older, cut, None, path, &RESTING),
        Err(EventError::Unsupported)
    );
}

#[test]
fn the_door_checks_time_then_path_then_sample() {
    let ports: &dyn PortSet = &Declared;
    let cut = Time::md(100);
    let port = DevicePath::port(0);
    let nested = |sockets| DevicePath { port: 0, sockets };
    let bad = DeviceInput {
        actions: 2,
        ..RESTING
    };
    for (at, path, input, answer) in [
        (None, port, RESTING, Ok(&EVERY_KIND)),
        (Some(cut), port, RESTING, Ok(&EVERY_KIND)),
        (None, nested([1, 0, 0]), RESTING, Ok(&EVERY_KIND)),
        (Some(Time::md(99)), port, RESTING, Err(EventError::Past)),
        (Some(Time::md(101)), port, RESTING, Err(EventError::Refused)),
        (
            Some(Time::a7800(1)),
            port,
            RESTING,
            Err(EventError::Refused),
        ),
        (None, nested([0, 1, 0]), RESTING, Err(EventError::Refused)),
        (
            None,
            nested([2, 0, 0]),
            RESTING,
            Err(EventError::Unsupported),
        ),
        (
            None,
            DevicePath::CONSOLE,
            RESTING,
            Err(EventError::Unsupported),
        ),
        (None, port, bad, Err(EventError::Refused)),
        // With two faults the earlier check answers.
        (
            Some(Time::md(99)),
            nested([0, 1, 0]),
            bad,
            Err(EventError::Past),
        ),
        (
            Some(Time::md(99)),
            nested([2, 0, 0]),
            bad,
            Err(EventError::Past),
        ),
        (Some(Time::md(99)), port, bad, Err(EventError::Past)),
        (
            Some(Time::md(101)),
            nested([2, 0, 0]),
            bad,
            Err(EventError::Refused),
        ),
        (None, nested([2, 0, 0]), bad, Err(EventError::Unsupported)),
    ] {
        assert_eq!(
            admit_device(ports, cut, at, path, &input),
            answer,
            "{at:?} {path:?} {input:?}"
        );
    }
}
