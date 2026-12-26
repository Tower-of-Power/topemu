// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{ControlError, PortDevice, controls::Side};

const fn key(code: u8, key: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code,
        key,
        label: key,
        usage,
        hint: Hint::None,
        quick: true,
        modifier: false,
    }
}

const fn cap(mark: &'static str, code: u8) -> Cap {
    Cap::Key {
        mark,
        code,
        width: 4,
    }
}

const SHIFT: KeySpec = KeySpec {
    quick: false,
    modifier: true,
    ..key(255, "shift", [0xe1, 0])
};

/// The bounds of every field: codes 0 and 255, a pad hint of 15, a code on two
/// caps and a host key in both columns of one key.
const GOOD: DeviceKeys = DeviceKeys {
    key: "test-keys",
    size: KeySize::Pad,
    rows: &[
        &[cap("Y", 0), Cap::Gap { width: 1 }, cap("YES", 0)],
        &[cap("2", 64), cap("SHIFT", 255)],
    ],
    keys: &[
        SHIFT,
        KeySpec {
            hint: Hint::Pad(15),
            ..key(0, "y", [0x1c, 0x1c])
        },
        key(64, "digit-2", [0x1f, 0x5a]),
    ],
    characters: &[
        Stroke {
            character: '2',
            code: 64,
            with: None,
        },
        Stroke {
            character: '"',
            code: 64,
            with: Some(255),
        },
    ],
    serial: false,
    tap: 1,
};

/// One key and its cap, with nothing else to go wrong.
const ONE: DeviceKeys = DeviceKeys {
    rows: &[&[cap("A", 1)]],
    keys: &[key(1, "a", [4, 0])],
    characters: &[],
    ..GOOD
};

/// Keys 1 and 2 with their caps; a case replaces the keys.
const TWO: DeviceKeys = DeviceKeys {
    rows: &[&[cap("A", 1), cap("B", 2)]],
    ..ONE
};

const FAULTS: &[(DeviceKeys, KeysError)] = &[
    (
        DeviceKeys {
            key: "Test Keys",
            ..ONE
        },
        KeysError::Name("Test Keys"),
    ),
    (DeviceKeys { tap: 0, ..ONE }, KeysError::Tap),
    (
        DeviceKeys {
            keys: &[key(1, "16", [4, 0])],
            ..ONE
        },
        KeysError::Name("16"),
    ),
    (
        DeviceKeys {
            keys: &[key(1, "typing", [4, 0])],
            ..ONE
        },
        KeysError::Name("typing"),
    ),
    (
        DeviceKeys {
            keys: &[key(1, "a", [4, 0]), key(2, "a", [5, 0])],
            ..TWO
        },
        KeysError::DuplicateName("a"),
    ),
    (
        DeviceKeys {
            keys: &[key(1, "a", [4, 0]), key(1, "b", [5, 0])],
            ..TWO
        },
        KeysError::DuplicateCode(1),
    ),
    (
        DeviceKeys {
            keys: &[key(1, "a", [4, 0]), key(2, "b", [0, 4])],
            ..TWO
        },
        KeysError::Usage(4),
    ),
    (
        DeviceKeys {
            keys: &[key(1, "a", [4, 0]), SHIFT],
            ..TWO
        },
        KeysError::ModifierOrder("shift"),
    ),
    (
        DeviceKeys {
            keys: &[KeySpec {
                hint: Hint::Pad(16),
                ..key(1, "a", [4, 0])
            }],
            ..ONE
        },
        KeysError::Hint("a"),
    ),
    (
        DeviceKeys {
            keys: &[KeySpec {
                hint: Hint::Trigger(Side::Left),
                ..key(1, "a", [4, 0])
            }],
            ..ONE
        },
        KeysError::Hint("a"),
    ),
    (
        DeviceKeys {
            rows: &[&[cap("A", 1), cap("B", 2)]],
            ..ONE
        },
        KeysError::Undeclared(2),
    ),
    (DeviceKeys { rows: &[], ..ONE }, KeysError::NoCap("a")),
    (
        DeviceKeys {
            rows: &[&[cap("A", 1), Cap::Gap { width: 0 }]],
            ..ONE
        },
        KeysError::Width,
    ),
    (
        DeviceKeys {
            rows: &[&[Cap::Key {
                mark: "A",
                code: 1,
                width: 0,
            }]],
            ..ONE
        },
        KeysError::Width,
    ),
    (
        DeviceKeys {
            characters: &[Stroke {
                character: 'b',
                code: 2,
                with: None,
            }],
            ..ONE
        },
        KeysError::Undeclared(2),
    ),
    (
        DeviceKeys {
            characters: &[Stroke {
                character: 'A',
                code: 1,
                with: Some(3),
            }],
            ..ONE
        },
        KeysError::Undeclared(3),
    ),
    (
        DeviceKeys {
            characters: &[Stroke {
                character: 'A',
                code: 1,
                with: Some(1),
            }],
            ..ONE
        },
        KeysError::NotModifier('A'),
    ),
    (
        DeviceKeys {
            characters: &[
                Stroke {
                    character: 'a',
                    code: 1,
                    with: None,
                },
                Stroke {
                    character: 'a',
                    code: 1,
                    with: None,
                },
            ],
            ..ONE
        },
        KeysError::DuplicateCharacter('a'),
    ),
];

#[test]
fn a_sound_declaration_passes() {
    assert_eq!(GOOD.validate(), Ok(()));
    assert_eq!(ONE.validate(), Ok(()));
}

#[test]
fn only_momentary_play_keys_can_start_a_game_with_or_without_a_pad_button() {
    const START: KeySpec = KeySpec {
        hint: Hint::StartKey,
        ..key(1, "a", [4, 0])
    };
    const WITH_PAD: KeySpec = KeySpec {
        hint: Hint::Starts(15),
        ..START
    };
    const VALID: &[&[KeySpec]] = &[&[START], &[WITH_PAD]];
    const INVALID: &[&[KeySpec]] = &[
        &[KeySpec {
            hint: Hint::Starts(16),
            ..START
        }],
        &[KeySpec {
            modifier: true,
            ..START
        }],
        &[KeySpec {
            quick: false,
            ..WITH_PAD
        }],
    ];
    assert_eq!(START.hint.pad(), None);
    assert_eq!(WITH_PAD.hint.pad(), Some(15));
    for &keys in VALID {
        assert_eq!(DeviceKeys { keys, ..ONE }.validate(), Ok(()));
    }
    for &keys in INVALID {
        assert_eq!(
            DeviceKeys { keys, ..ONE }.validate(),
            Err(KeysError::Hint("a"))
        );
    }
}

#[test]
fn a_faulty_declaration_names_its_fault() {
    for (keys, error) in FAULTS {
        assert_eq!(keys.validate(), Err(*error));
    }
}

#[test]
fn a_code_is_one_bit_of_the_set() {
    for (code, word, bit) in [(0, 0, 0), (63, 0, 63), (64, 1, 0), (255, 3, 63)] {
        let mut words = [0; 4];
        words[word] = 1 << bit;
        let set = KeySet::EMPTY.with(code);
        assert_eq!(set, KeySet(words), "{code}");
        for other in 0..=255 {
            assert_eq!(set.contains(other), other == code);
        }
        assert_eq!(set.with(code), set);
        assert_eq!(set.without(code), KeySet::EMPTY);
    }
}

#[test]
fn a_set_holds_declared_keys_only() {
    let all = KeySet::EMPTY.with(0).with(64).with(255);
    assert_eq!(GOOD.check(&KeySet::EMPTY), Ok(()));
    assert_eq!(GOOD.check(&all), Ok(()));
    for code in (0..=255).filter(|&code| !all.contains(code)) {
        assert_eq!(
            GOOD.check(&all.with(code)),
            Err(EventError::Refused),
            "{code}"
        );
    }
}

/// A keyboard on the case and a keypad in port 1, and no more.
struct Declared;

/// A family that implements only the older methods.
struct Older;

macro_rules! no_devices {
    () => {
        fn devices(&self, _: u32) -> &[PortDevice] {
            &[]
        }
        fn device(&self, _: u32) -> Option<u32> {
            None
        }
        fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }
    };
}

impl PortSet for Older {
    no_devices!();
}

impl PortSet for Declared {
    no_devices!();
    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        if path == DevicePath::CONSOLE {
            Some(&GOOD)
        } else {
            (path == DevicePath::port(1)).then_some(&ONE)
        }
    }
}

#[test]
fn a_family_without_declarations_supports_no_keys_event() {
    for path in [DevicePath::port(0), DevicePath::CONSOLE] {
        assert_eq!(Older.keys(path), None);
        assert_eq!(Older.key_state(path), None);
        assert_eq!(
            admit_keys(&Older, Time::md(100), None, path, &KeySet::EMPTY),
            Err(EventError::Unsupported)
        );
    }
}

#[test]
fn the_door_checks_time_then_path_then_keys() {
    let ports: &dyn PortSet = &Declared;
    let cut = Time::md(100);
    let early = Some(Time::md(99));
    let gap = DevicePath {
        port: 1,
        sockets: [0, 1, 0],
    };
    let a = KeySet::EMPTY.with(1);
    let bad = KeySet::EMPTY.with(2);
    for (at, path, down, answer) in [
        (None, DevicePath::port(1), a, Ok(&ONE)),
        (Some(cut), DevicePath::port(1), a, Ok(&ONE)),
        (None, DevicePath::CONSOLE, KeySet::EMPTY, Ok(&GOOD)),
        // Each path has its own keys.
        (None, DevicePath::CONSOLE, a, Err(EventError::Refused)),
        (None, DevicePath::port(1), bad, Err(EventError::Refused)),
        (None, DevicePath::port(0), a, Err(EventError::Unsupported)),
        (None, gap, a, Err(EventError::Refused)),
        (early, DevicePath::port(1), a, Err(EventError::Past)),
        (
            Some(Time::md(101)),
            DevicePath::port(1),
            a,
            Err(EventError::Refused),
        ),
        (
            Some(Time::a7800(100)),
            DevicePath::port(1),
            a,
            Err(EventError::Refused),
        ),
        // With two faults the earlier check answers.
        (early, gap, bad, Err(EventError::Past)),
        (None, DevicePath::port(0), bad, Err(EventError::Unsupported)),
    ] {
        assert_eq!(
            admit_keys(ports, cut, at, path, &down),
            answer,
            "{at:?} {path:?} {down:?}"
        );
    }
}
