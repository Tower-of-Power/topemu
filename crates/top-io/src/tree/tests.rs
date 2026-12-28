// SPDX-License-Identifier: MPL-2.0
use super::*;
use Change::{Insert, Plug, Unplug};

const ROOT: DevicePath = DevicePath::port(0);
const OTHER: DevicePath = DevicePath::port(1);
const FIRST: DevicePath = path([1, 0, 0]);
const SECOND: DevicePath = path([2, 0, 0]);
const PACK: DevicePath = path([1, 1, 0]);
const CARD: DevicePath = path([1, 1, 3]);

const fn path(sockets: [u8; 3]) -> DevicePath {
    DevicePath { port: 0, sockets }
}

const fn connector(number: u32, choices: &'static [Device]) -> Connector {
    Connector { number, choices }
}

const fn device(id: u32, sockets: &'static [Connector]) -> Device {
    Device {
        id,
        sockets,
        also_claims: None,
        needs_image: false,
    }
}

const LEAF: &[Device] = &[device(1, &[])];
const MEDIA: &[Device] = &[Device {
    needs_image: true,
    ..device(4, &[])
}];
const PACKS: &[Device] = &[device(3, &[connector(3, MEDIA)])];
const PADS: &[Device] = &[device(2, &[connector(1, PACKS)])];
const HUB: &[Connector] = &[connector(1, PADS), connector(2, PADS)];
const PORTS: &[Connector] = &[
    connector(
        0,
        &[
            device(1, &[]),
            device(2, HUB),
            Device {
                also_claims: Some(1),
                ..device(3, HUB)
            },
        ],
    ),
    connector(1, LEAF),
];

fn edit(tree: &mut Tree, path: DevicePath, change: Change) -> Result<(), Error> {
    let cut = Time {
        edge: 7,
        ..Time::default()
    };
    tree.apply(cut, cut, path, change)
}

#[test]
fn flat_port_distinguishes_empty_missing_and_occupied() {
    let mut tree = Tree::new(PORTS).unwrap();
    assert_eq!(tree.ports().len(), 2);
    assert!(tree.connector(ROOT).is_some());
    assert_eq!(tree.at(ROOT), None);
    assert_eq!(edit(&mut tree, ROOT, Unplug), Err(Error::Empty));
    assert_eq!(edit(&mut tree, FIRST, Plug(2)), Err(Error::NoConnector));
    edit(&mut tree, ROOT, Plug(1)).unwrap();
    assert_eq!(edit(&mut tree, ROOT, Plug(2)), Err(Error::Occupied));
    assert_eq!(tree.at(ROOT).unwrap().device, 1);
    assert!(tree.connector(FIRST).is_none());
    edit(&mut tree, ROOT, Unplug).unwrap();
    assert!(tree.parts().is_empty());
}

#[test]
fn a_controller_and_pack_can_each_be_replaced_at_the_same_cut() {
    let mut tree = Tree::new(PORTS).unwrap();
    edit(&mut tree, ROOT, Plug(2)).unwrap();
    assert_eq!(edit(&mut tree, PACK, Plug(3)), Err(Error::NoConnector));
    edit(&mut tree, FIRST, Plug(2)).unwrap();
    assert_eq!(tree.connector(PACK).unwrap().choices[0].id, 3);
    edit(&mut tree, PACK, Plug(3)).unwrap();
    edit(&mut tree, PACK, Unplug).unwrap();
    assert!(tree.at(FIRST).is_some());
    edit(&mut tree, PACK, Plug(3)).unwrap();
    edit(&mut tree, FIRST, Unplug).unwrap();
    edit(&mut tree, FIRST, Plug(2)).unwrap();
    assert_eq!(tree.at(PACK), None);
    assert!(tree.connector(CARD).is_none());
}

#[test]
fn a_full_path_needs_an_image_and_removal_visits_children_first() {
    let mut tree = Tree::new(PORTS).unwrap();
    for (at, id) in [(ROOT, 2), (SECOND, 2), (FIRST, 2), (PACK, 3), (OTHER, 1)] {
        edit(&mut tree, at, Plug(id)).unwrap();
    }
    assert_eq!(edit(&mut tree, CARD, Plug(4)), Err(Error::Incompatible));
    edit(&mut tree, CARD, Insert(4)).unwrap();
    assert!(
        tree.removals(ROOT)
            .map(|p| p.path)
            .eq([SECOND, CARD, PACK, FIRST, ROOT])
    );
    assert_eq!(round_trip(&tree).parts(), tree.parts());
    edit(&mut tree, FIRST, Unplug).unwrap();
    assert!(
        tree.parts()
            .iter()
            .map(|p| p.path)
            .eq([ROOT, SECOND, OTHER])
    );
    edit(&mut tree, ROOT, Unplug).unwrap();
    assert_eq!(tree.parts(), &[tree.at(OTHER).unwrap()]);
}

#[test]
fn a_two_plug_device_reserves_and_releases_both_ports_atomically() {
    let mut tree = Tree::new(PORTS).unwrap();
    edit(&mut tree, OTHER, Plug(1)).unwrap();
    assert_eq!(edit(&mut tree, ROOT, Plug(3)), Err(Error::Occupied));
    assert_eq!(tree.at(ROOT), None);
    edit(&mut tree, OTHER, Unplug).unwrap();
    edit(&mut tree, ROOT, Plug(3)).unwrap();
    edit(&mut tree, FIRST, Plug(2)).unwrap();
    assert_eq!(tree.claimed_by(1), Some(ROOT));
    assert_eq!(round_trip(&tree).claimed_by(1), Some(ROOT));
    assert_eq!(edit(&mut tree, OTHER, Plug(1)), Err(Error::NoConnector));
    assert_eq!(edit(&mut tree, OTHER, Unplug), Err(Error::NoConnector));
    assert_eq!(tree.parts().len(), 2);
    edit(&mut tree, ROOT, Unplug).unwrap();
    assert_eq!(tree.claimed_by(1), None);
    edit(&mut tree, OTHER, Plug(1)).unwrap();
}

#[test]
fn refused_edits_never_advance_the_tree() {
    let mut tree = Tree::new(PORTS).unwrap();
    let cut = Time {
        edge: 7,
        ..Time::default()
    };
    for at in [
        Time { edge: 6, ..cut },
        Time { edge: 8, ..cut },
        Time::pce(7),
    ] {
        assert_eq!(tree.apply(cut, at, ROOT, Plug(2)), Err(Error::WrongCut));
    }
    for change in [Plug(0), Plug(4), Insert(2)] {
        assert_eq!(edit(&mut tree, ROOT, change), Err(Error::Incompatible));
    }
    assert!(tree.parts().is_empty());
    edit(&mut tree, ROOT, Plug(2)).unwrap();
    for at in [path([0, 1, 0]), path([3, 0, 0]), DevicePath::CONSOLE] {
        assert_eq!(edit(&mut tree, at, Plug(2)), Err(Error::NoConnector));
        assert_eq!(tree.removals(at).count(), 0);
    }
    assert_eq!(edit(&mut tree, FIRST, Plug(1)), Err(Error::Incompatible));
    assert_eq!(tree.parts().len(), 1);
}

#[test]
fn shared_choices_are_legal_but_back_edges_and_a_fourth_socket_are_not() {
    static CYCLE: [Device; 1] = [device(1, &[connector(1, &CYCLE)])];
    const DEEP: &[Device] = &[device(9, &[connector(1, &[device(2, HUB)])])];
    const CYCLIC: &[Connector] = &[connector(0, &CYCLE)];
    const TOO_DEEP: &[Connector] = &[connector(0, DEEP)];
    assert!(Tree::new(PORTS).is_ok());
    assert_eq!(Tree::new(CYCLIC).err(), Some(Error::Cycle));
    assert_eq!(Tree::new(TOO_DEEP).err(), Some(Error::TooDeep));
}

#[test]
fn ambiguous_numbers_and_impossible_spans_are_refused() {
    const BAD: &[&[Connector]] = &[
        &[connector(u32::MAX, LEAF)],
        &[connector(0, LEAF), connector(0, LEAF)],
        &[connector(0, &[device(0, &[])])],
        &[connector(0, &[device(1, &[]), device(1, &[])])],
        &[connector(0, &[device(1, &[connector(0, LEAF)])])],
        &[connector(0, &[device(1, &[connector(256, LEAF)])])],
        &[connector(
            0,
            &[Device {
                also_claims: Some(1),
                ..device(1, &[])
            }],
        )],
        &[connector(
            0,
            &[Device {
                also_claims: Some(0),
                ..device(1, &[])
            }],
        )],
    ];
    for ports in BAD {
        assert_eq!(Tree::new(ports).err(), Some(Error::InvalidDeclaration));
    }
}

#[test]
fn the_part_limit_is_checked_before_insertion_and_space_is_reusable() {
    const fn many_ports() -> [Connector; MAX_PARTS + 1] {
        let mut ports = [const { connector(0, LEAF) }; MAX_PARTS + 1];
        let mut i = 0_u8;
        while (i as usize) < ports.len() {
            ports[i as usize].number = i as u32;
            i += 1;
        }
        ports
    }
    static MANY: [Connector; MAX_PARTS + 1] = many_ports();
    let mut tree = Tree::new(&MANY).unwrap();
    for port in &MANY[1..] {
        edit(&mut tree, DevicePath::port(port.number), Plug(1)).unwrap();
    }
    assert_eq!(edit(&mut tree, ROOT, Plug(1)), Err(Error::Full));
    assert_eq!(tree.parts().len(), MAX_PARTS);
    edit(&mut tree, OTHER, Unplug).unwrap();
    edit(&mut tree, ROOT, Plug(1)).unwrap();
    assert_eq!(tree.parts()[0].path, ROOT);
}

struct Bytes {
    data: [u8; 2 + MAX_PARTS * 11],
    len: usize,
}

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.data[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

fn encode(tree: &Tree) -> Bytes {
    let mut out = Bytes {
        data: [0; 2 + MAX_PARTS * 11],
        len: 0,
    };
    tree.write(&mut out);
    out
}

fn round_trip(tree: &Tree) -> Tree {
    let bytes = encode(tree);
    Tree::read(PORTS, &bytes.data[..bytes.len]).unwrap()
}

#[test]
fn identity_depends_on_paths_and_devices_only() {
    let mut tree = Tree::new(PORTS).unwrap();
    edit(&mut tree, OTHER, Plug(1)).unwrap();
    edit(&mut tree, ROOT, Plug(2)).unwrap();
    edit(&mut tree, SECOND, Plug(2)).unwrap();
    let golden = [
        1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0,
        0, 0, 0, 0, 1,
    ];
    let bytes = encode(&tree);
    assert_eq!(&bytes.data[..bytes.len], &golden);
    edit(&mut tree, OTHER, Unplug).unwrap();
    edit(&mut tree, SECOND, Unplug).unwrap();
    edit(&mut tree, FIRST, Plug(2)).unwrap();
    edit(&mut tree, OTHER, Plug(1)).unwrap();
    assert_ne!(encode(&tree).data, bytes.data);
    edit(&mut tree, FIRST, Unplug).unwrap();
    edit(&mut tree, SECOND, Plug(2)).unwrap();
    assert_eq!(encode(&tree).data, bytes.data);
    assert_eq!(round_trip(&tree).parts(), tree.parts());
}

#[test]
fn decoding_rejects_noncanonical_order_duplicates_orphans_and_trailing_data() {
    let mut tree = Tree::new(PORTS).unwrap();
    edit(&mut tree, ROOT, Plug(2)).unwrap();
    edit(&mut tree, FIRST, Plug(2)).unwrap();
    let mut bytes = encode(&tree);
    assert!(Tree::read(PORTS, &bytes.data[..bytes.len - 1]).is_err());
    assert!(Tree::read(PORTS, &bytes.data[..bytes.len + 1]).is_err());
    let data = &mut bytes.data[..bytes.len];
    data[0] = 2;
    assert!(Tree::read(PORTS, data).is_err());
    data[0] = 1;
    data[17] = 0;
    assert!(Tree::read(PORTS, data).is_err());
    // Two individually legal roots in descending order.
    data[5] = 1;
    data[12] = 1;
    assert_eq!(Tree::read(PORTS, data).err(), Some(Error::InvalidEncoding));
    data[5] = 0;
    data[17] = 1;
    // A child of a leaf is an orphan.
    assert!(Tree::read(PORTS, data).is_err());
}
