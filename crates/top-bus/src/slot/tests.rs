// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;

const PLAIN: UnitDecl = UnitDecl {
    id: 1,
    kind: UnitKind::Passive,
    image: Image::None,
    through: None,
    own: &[],
    video: Output::None,
    audio: Output::None,
    state: &[],
};
const CART: UnitDecl = UnitDecl {
    image: Image::Required,
    ..PLAIN
};
const RUNS: Active = Active {
    masters: 0,
    independent: false,
    domains: &[],
    contains: None,
    host: Host::Runs,
};

const fn slot(number: u32, units: &'static [UnitDecl]) -> SlotDecl {
    SlotDecl { number, units }
}

const fn id(path: [u8; 4], chunk: ChunkId) -> StateId {
    StateId { path, chunk }
}

const fn at(port: u32, sockets: [u8; 3]) -> DevicePath {
    DevicePath { port, sockets }
}

const fn part(at: DevicePath, unit: u32) -> Part {
    Part {
        at,
        unit,
        config: [0; 16],
        image: None,
    }
}

const fn game(at: DevicePath, unit: u32) -> Part {
    Part {
        image: Some([7; 32]),
        ..part(at, unit)
    }
}

/// Unit 3 behind unit 2, with other instance paths than at the console.
const RAM_BEHIND: UnitDecl = UnitDecl {
    id: 3,
    through: Some(slot(1, &[CART])),
    state: RAM_BEHIND_STATE,
    ..PLAIN
};
const RAM_BEHIND_STATE: &[StateId] = &[id([5, 1, 0, 0], *b"RAMX")];
const VOICE: UnitDecl = UnitDecl {
    id: 2,
    kind: UnitKind::Clocked,
    audio: Output::Mixed,
    through: Some(slot(1, &[CART, RAM_BEHIND])),
    state: VOICE_STATE,
    ..PLAIN
};
const VOICE_STATE: &[StateId] = &[id([5, 0, 0, 0], *b"VOIC"), id([5, 1, 0, 0], *b"SPCH")];
/// Wrong on purpose: it reuses the instance of [`RAM`], which it is behind.
const CLASHING: UnitDecl = UnitDecl {
    id: 4,
    state: RAM_STATE,
    ..PLAIN
};
const RAM: UnitDecl = UnitDecl {
    id: 3,
    through: Some(slot(1, &[CART, CLASHING])),
    state: RAM_STATE,
    ..PLAIN
};
const RAM_STATE: &[StateId] = &[id([5, 0, 0, 0], *b"RAMX")];
/// The longest chain is unit 2, unit 3, cartridge. Unit 3 also fits the
/// console directly, but unit 2 does not fit behind it.
const CHAIN: &[SlotDecl] = &[slot(4, &[CART, VOICE, RAM])];

/// An instance that the host and the contained machine both have, each in a
/// scope of its own.
const SHARED_STATE: &[StateId] = &[id([1, 0, 0, 0], *b"RAMX")];
const GUEST_RAM: UnitDecl = UnitDecl {
    id: 2,
    state: SHARED_STATE,
    ..PLAIN
};
/// A console with a native slot and an expansion connector that takes a
/// board of another family.
const HOSTED: UnitDecl = UnitDecl {
    id: 2,
    kind: UnitKind::Active(Active {
        contains: Some("a2600"),
        host: Host::Cold,
        ..RUNS
    }),
    own: &[slot(1, &[CART, GUEST_RAM])],
    state: SHARED_STATE,
    video: Output::Selected,
    audio: Output::Selected,
    ..PLAIN
};
const CONSOLE: &[SlotDecl] = &[
    slot(4, &[CART]),
    slot(5, &[PLAIN, HOSTED]),
    slot(6, &[PLAIN]),
];

type Case<'a> = (&'a [Part], Option<(DevicePath, Reason)>);

fn why(slots: &'static [SlotDecl], parts: &[Part]) -> Option<(DevicePath, Reason)> {
    match Assembly::new(slots, parts) {
        Err(Refusal::Part { at, why, .. }) => Some((at, why)),
        Err(Refusal::Declaration(error)) => panic!("{error:?}"),
        Ok(_) => None,
    }
}

#[test]
fn a_chain_is_visited_from_the_console_outwards() {
    let parts = [
        part(at(4, [0; 3]), 2),
        part(at(4, [1, 0, 0]), 3),
        game(at(4, [1, 1, 0]), 1),
    ];
    let assembly = Assembly::new(CHAIN, &parts).unwrap();
    let ids = |path| assembly.chain(path).map(|(part, _)| part.unit);
    assert!(ids(parts[0].at).eq([2, 3, 1]));
    assert!(ids(parts[1].at).eq([3, 1]));
    assert!(assembly.units().map(|(part, _)| part.unit).eq([2, 3, 1]));

    let alone = Assembly::new(CHAIN, &parts[..1]).unwrap();
    assert!(alone.slot(at(4, [1, 0, 0])).is_some());
    assert!(alone.slot(at(4, [1, 1, 0])).is_none());
    assert_eq!(alone.chain(at(4, [1, 0, 0])).count(), 0);
}

#[test]
fn a_refusal_names_the_part_and_the_reason() {
    let root = at(4, [0; 3]);
    let next = at(4, [1, 0, 0]);
    let cases: [Case<'_>; 9] = [
        (&[], None),
        (&[game(root, 1)], None),
        (&[part(root, 1)], Some((root, Reason::MissingImage))),
        (&[game(root, 2)], Some((root, Reason::UnexpectedImage))),
        (&[part(root, 9)], Some((root, Reason::Incompatible))),
        (&[game(next, 1)], Some((next, Reason::NoSlot))),
        (
            &[game(root, 1), game(next, 1)],
            Some((next, Reason::NoSlot)),
        ),
        (&[game(root, 1), game(root, 1)], Some((root, Reason::Order))),
        (
            &[part(root, 3), part(next, 4)],
            Some((next, Reason::StateClash)),
        ),
    ];
    for (parts, expected) in cases {
        assert_eq!(why(CHAIN, parts), expected, "{parts:?}");
    }
    let gap = at(4, [0, 1, 0]);
    assert_eq!(why(CHAIN, &[game(gap, 1)]), Some((gap, Reason::NoSlot)));
}

#[test]
fn a_board_that_holds_the_console_cold_leaves_no_other_slot() {
    let module = part(at(5, [0; 3]), 2);
    let inner = game(at(5, [1, 0, 0]), 1);
    let native = game(at(4, [0; 3]), 1);
    let parts = [module, inner];
    let assembly = Assembly::new(CONSOLE, &parts).unwrap();
    let (_, unit) = assembly.units().next().unwrap();
    let UnitKind::Active(active) = unit.kind else {
        panic!("a whole machine is active");
    };
    assert_eq!((active.contains, active.masters), (Some("a2600"), 0));
    // The inner cartridge is on the module's own bus, not behind it.
    assert_eq!(assembly.chain(module.at).count(), 1);
    assert_eq!(
        why(CONSOLE, &[native, module, inner]),
        Some((native.at, Reason::HostCold))
    );
    assert_eq!(why(CONSOLE, &[native, part(module.at, 1)]), None);
    // A part that does not fit at all is named before a dead slot.
    let unknown = part(at(6, [0; 3]), 9);
    assert_eq!(
        why(CONSOLE, &[native, module, unknown]),
        Some((unknown.at, Reason::Incompatible))
    );
    assert_eq!(
        why(CONSOLE, &[module, part(unknown.at, 1)]),
        Some((unknown.at, Reason::HostCold))
    );
}

#[test]
fn a_contained_machine_has_its_own_state_paths() {
    let module = part(at(5, [0; 3]), 2);
    let inner = part(at(5, [1, 0, 0]), 2);
    let parts = [module, inner];
    let assembly = Assembly::new(CONSOLE, &parts).unwrap();
    assert_eq!(assembly.guest(module.at), None);
    assert_eq!(assembly.guest(inner.at), Some(module.at));
}

#[test]
fn an_active_unit_states_why_it_is_one() {
    const fn active(active: Active) -> UnitDecl {
        UnitDecl {
            kind: UnitKind::Active(active),
            ..HOSTED
        }
    }
    const COLD: Active = Active {
        contains: Some("a2600"),
        host: Host::Cold,
        ..RUNS
    };
    const MASTERS: UnitDecl = active(Active { masters: 4, ..RUNS });
    const ALONE: UnitDecl = active(Active {
        independent: true,
        ..RUNS
    });
    const DOMAINS: UnitDecl = active(Active {
        domains: &[DomainId::Cd, DomainId::Drive],
        ..RUNS
    });
    const GUEST: UnitDecl = UnitDecl {
        video: Output::Mixed,
        audio: Output::Mixed,
        ..active(Active {
            contains: Some("gb"),
            ..RUNS
        })
    };
    const TWICE: &[StateId] = &[id([5; 4], *b"RAMX"), id([5; 4], *b"RAMX")];
    const GOOD: &[SlotDecl] = &[
        slot(0, &[MASTERS]),
        slot(1, &[DOMAINS]),
        slot(2, &[GUEST]),
        slot(3, &[HOSTED]),
        slot(4, &[ALONE]),
    ];
    const BAD: &[&[SlotDecl]] = &[
        &[slot(0, &[active(RUNS)])],
        &[slot(
            0,
            &[active(Active {
                contains: Some(""),
                ..RUNS
            })],
        )],
        &[slot(0, &[active(Active { masters: 1, ..COLD })])],
        &[slot(
            0,
            &[active(Active {
                domains: &[DomainId::Cd, DomainId::Drive],
                contains: None,
                ..COLD
            })],
        )],
        &[slot(
            0,
            &[UnitDecl {
                audio: Output::Mixed,
                ..HOSTED
            }],
        )],
        &[slot(
            0,
            &[UnitDecl {
                through: Some(slot(2, &[CART])),
                ..HOSTED
            }],
        )],
        &[slot(
            0,
            &[UnitDecl {
                own: &[slot(1, &[HOSTED])],
                ..PLAIN
            }],
        )],
        &[slot(
            0,
            &[UnitDecl {
                state: TWICE,
                ..PLAIN
            }],
        )],
    ];
    assert_eq!(validate(GOOD), Ok(()));
    for (i, slots) in BAD.iter().enumerate() {
        assert_eq!(validate(slots), Err(DeclError::Unit), "{i}");
    }
}

#[test]
fn ambiguous_numbers_and_endless_chains_are_refused() {
    static LOOP: [SlotDecl; 1] = [SlotDecl {
        number: 1,
        units: &[UnitDecl {
            own: &LOOP,
            ..PLAIN
        }],
    }];
    const BAD: &[&[SlotDecl]] = &[
        &[slot(u32::MAX, &[])],
        &[slot(4, &[]), slot(4, &[])],
        &[slot(4, &[PLAIN, PLAIN])],
        &[slot(4, &[UnitDecl { id: 0, ..PLAIN }])],
        &[slot(
            4,
            &[UnitDecl {
                own: &[slot(0, &[])],
                ..PLAIN
            }],
        )],
        &[slot(
            4,
            &[UnitDecl {
                own: &[slot(256, &[])],
                ..PLAIN
            }],
        )],
        &[slot(
            4,
            &[UnitDecl {
                through: Some(slot(1, &[])),
                own: &[slot(1, &[])],
                ..PLAIN
            }],
        )],
    ];
    for (i, slots) in BAD.iter().enumerate() {
        assert_eq!(validate(slots), Err(DeclError::Number), "{i}");
    }
    assert_eq!(validate(&LOOP), Err(DeclError::TooDeep));
    assert_eq!(
        Assembly::new(&LOOP, &[]).err(),
        Some(Refusal::Declaration(DeclError::TooDeep))
    );
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn bytes_in(slots: &'static [SlotDecl], parts: &[Part]) -> Vec<u8> {
    let mut out = Bytes(Vec::new());
    Assembly::new(slots, parts).unwrap().write(&mut out);
    out.0
}

fn bytes(parts: &[Part]) -> Vec<u8> {
    bytes_in(CHAIN, parts)
}

#[test]
fn identity_bytes_name_the_unit_its_place_and_its_image() {
    let [root, next, last] = [[0; 3], [1, 0, 0], [1, 1, 0]].map(|sockets| at(4, sockets));
    assert!(bytes(&[]).is_empty());

    let mut golden = Vec::from([1, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 1]);
    golden.extend([0; 16]);
    golden.push(1);
    golden.extend([7; 32]);
    golden.push(0);
    assert_eq!(bytes(&[game(root, 1)]), golden);

    let configured = Part {
        config: [1; 16],
        ..part(root, 2)
    };
    let all = [
        bytes(&[]),
        golden,
        bytes(&[part(root, 2)]),
        bytes(&[configured]),
        bytes(&[part(root, 3)]),
        bytes(&[part(root, 2), game(next, 1)]),
        bytes(&[part(root, 3), game(next, 1)]),
        bytes(&[part(root, 2), part(next, 3), game(last, 1)]),
    ];
    for (i, one) in all.iter().enumerate() {
        assert!(!all[..i].contains(one), "{i}");
    }
}

#[test]
fn a_missing_optional_image_is_not_an_image_of_zeros() {
    const SLOTS: &[SlotDecl] = &[slot(
        4,
        &[UnitDecl {
            image: Image::Optional,
            ..PLAIN
        }],
    )];
    let unit = Part {
        config: [3; 16],
        ..part(at(4, [0; 3]), 1)
    };
    let [absent, zeros, other] = [None, Some([0; 32]), Some([7; 32])]
        .map(|image| bytes_in(SLOTS, &[Part { image, ..unit }]));
    assert_ne!(absent, zeros);
    assert_ne!(absent, other);
    assert_ne!(zeros, other);
}

/// An eight-bit bus with wired-AND data and one request line.
struct TestBus;

struct Access {
    address: u8,
    write: bool,
}

impl SlotBus for TestBus {
    type Cycle = Access;
    type Data = u8;
    type Lines = bool;

    fn settle(near: u8, far: u8) -> u8 {
        near & far
    }

    fn join(near: bool, far: bool) -> bool {
        near | far
    }
}

/// One register that a read clears, and a timer that pulls the line.
#[derive(Default)]
struct Register {
    address: u8,
    value: u8,
    due: Option<u64>,
    pulls: bool,
}

impl SlotUnit<TestBus> for Register {
    fn drive(&self, cycle: &Access) -> Option<u8> {
        (!cycle.write && cycle.address == self.address).then_some(self.value)
    }

    fn commit(&mut self, cycle: &Access, data: u8) {
        if cycle.address == self.address {
            self.value = if cycle.write { data } else { 0 };
        }
    }

    fn lines(&self) -> bool {
        self.pulls
    }

    fn next_change(&self) -> Option<u64> {
        self.due
    }

    fn advance(&mut self, to: u64) {
        if self.due.is_some_and(|due| due <= to) {
            self.due = None;
            self.pulls = true;
        }
    }
}

/// Answers its register before the slot behind it, and lets writes through.
#[derive(Default)]
struct Ahead(Register);

/// A bank latch at `$FF` that moves the addresses the next unit sees. Bank 0
/// keeps every cycle, as a unit that waits for its configuration does.
#[derive(Default)]
struct Bank(u8);

impl SlotUnit<TestBus> for Ahead {
    fn drive(&self, cycle: &Access) -> Option<u8> {
        self.0.drive(cycle)
    }

    fn commit(&mut self, cycle: &Access, data: u8) {
        self.0.commit(cycle, data);
    }

    fn lines(&self) -> bool {
        self.0.lines()
    }

    fn next_change(&self) -> Option<u64> {
        self.0.next_change()
    }

    fn advance(&mut self, to: u64) {
        self.0.advance(to);
    }
}

impl PassThrough<TestBus> for Ahead {
    fn forward(&self, &Access { address, write }: &Access) -> Option<Access> {
        (write || address != self.0.address).then_some(Access { address, write })
    }
}

impl SlotUnit<TestBus> for Bank {
    fn drive(&self, _: &Access) -> Option<u8> {
        None
    }

    fn commit(&mut self, cycle: &Access, data: u8) {
        if cycle.write && cycle.address == 0xff {
            self.0 = data;
        }
    }
}

impl PassThrough<TestBus> for Bank {
    fn forward(&self, cycle: &Access) -> Option<Access> {
        (self.0 != 0).then(|| Access {
            address: cycle.address.wrapping_add(self.0),
            write: cycle.write,
        })
    }

    fn forward_lines(&self, far: bool) -> bool {
        far && self.0 != 0
    }
}

fn register(address: u8, value: u8) -> Register {
    Register {
        address,
        value,
        ..Register::default()
    }
}

/// Open bus is `$FF`.
fn read(slot: &mut impl SlotUnit<TestBus>, address: u8) -> u8 {
    let cycle = Access {
        address,
        write: false,
    };
    let data = slot.drive(&cycle).unwrap_or(0xff);
    slot.commit(&cycle, data);
    data
}

fn write(slot: &mut impl SlotUnit<TestBus>, address: u8, data: u8) {
    let cycle = Access {
        address,
        write: true,
    };
    assert_eq!(slot.drive(&cycle), None);
    slot.commit(&cycle, data);
}

fn pending(slot: &impl SlotUnit<TestBus>) -> (Option<u64>, bool) {
    (slot.next_change(), slot.lines())
}

#[test]
fn a_unit_answers_ahead_of_the_cartridge_and_shares_its_writes() {
    let mut slot = Through {
        unit: Ahead(register(0x80, 0x11)),
        next: Some(register(0x80, 0x22)),
    };
    assert_eq!(read(&mut slot, 0x80), 0x11);
    // The read that the unit kept did not clear the register behind it.
    assert_eq!(slot.next.as_ref().unwrap().value, 0x22);
    assert_eq!(slot.unit.0.value, 0);
    write(&mut slot, 0x80, 0x33);
    assert_eq!(slot.next.as_ref().unwrap().value, 0x33);
    assert_eq!(slot.unit.0.value, 0x33);
}

#[test]
fn a_latch_moves_what_the_next_unit_sees_from_the_next_cycle() {
    let mut slot = Through {
        unit: Bank(0),
        next: register(0x20, 0x44),
    };
    assert_eq!(read(&mut slot, 0x20), 0xff);
    write(&mut slot, 0xff, 0x10);
    assert_eq!(read(&mut slot, 0x10), 0x44);

    // Bank $21 maps $FF to $20, so the write that leaves it still lands there.
    slot.unit.0 = 0x21;
    write(&mut slot, 0xff, 0x01);
    assert_eq!((slot.unit.0, slot.next.value), (0x01, 0x01));
}

#[test]
fn two_drivers_settle_and_an_empty_slot_is_silent() {
    struct Beside(Register);
    impl SlotUnit<TestBus> for Beside {
        fn drive(&self, cycle: &Access) -> Option<u8> {
            self.0.drive(cycle)
        }
        fn commit(&mut self, cycle: &Access, data: u8) {
            self.0.commit(cycle, data);
        }
    }
    impl PassThrough<TestBus> for Beside {
        fn forward(&self, &Access { address, write }: &Access) -> Option<Access> {
            Some(Access { address, write })
        }
    }
    let mut slot = Through {
        unit: Beside(register(1, 0xf0)),
        next: Some(register(1, 0x3c)),
    };
    assert_eq!(read(&mut slot, 1), 0x30);
    slot.next = None;
    slot.unit.0.value = 0xf0;
    assert_eq!(read(&mut slot, 1), 0xf0);
    assert_eq!(read(&mut slot, 2), 0xff);
    assert_eq!(pending(&slot), (None, false));
}

#[test]
fn a_chain_reports_the_earliest_change_and_joins_its_lines() {
    let timer = |due| Register {
        due: Some(due),
        ..Register::default()
    };
    let mut slot = Through {
        unit: Bank(0),
        next: Through {
            unit: Ahead(timer(30)),
            next: Some(timer(20)),
        },
    };
    assert_eq!(pending(&slot), (Some(20), false));
    slot.advance(20);
    // The bank keeps the line back too, until it is configured.
    assert_eq!(pending(&slot), (Some(30), false));
    write(&mut slot, 0xff, 1);
    assert_eq!(pending(&slot), (Some(30), true));
    slot.advance(40);
    assert_eq!(pending(&slot), (None, true));
}
