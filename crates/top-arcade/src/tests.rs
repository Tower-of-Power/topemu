// SPDX-License-Identifier: MPL-2.0
use super::*;

const REGION: RomRegion = RomRegion {
    id: RegionId::MainCpu,
    length: 16,
    erased: b'.',
};
const ROM: RomEntry = RomEntry {
    name: "part",
    region: RegionId::MainCpu,
    offset: 0,
    length: 4,
    op: LoadOp::Raw,
    sha1: [
        129, 254, 139, 254, 135, 87, 108, 62, 203, 34, 66, 111, 142, 87, 132, 115, 130, 145, 122,
        207,
    ],
    crc32: 0xed82_cd11,
    flags: RomFlags::NONE,
};
const ALT: RomEntry = RomEntry {
    name: "replacement",
    sha1: [
        160, 216, 167, 39, 151, 181, 24, 95, 9, 122, 79, 15, 140, 199, 177, 157, 152, 183, 42, 94,
    ],
    crc32: 0xc363_244c,
    ..ROM
};
const SET: RomSetDef = RomSetDef {
    regions: &[REGION],
    entries: &[ROM],
    ..RomSetDef::empty("parent")
};
const MEMBERS: &[(&str, &[u8])] = &[("renamed", b"abcd"), ("other", b"wxyz")];
const EMPTY: DriverRegistry = DriverRegistry {
    games: &[],
    auxiliary: &[],
};

fn load(set: &'static RomSetDef) -> Result<LoadedRegions, RomError> {
    assemble_regions(&EMPTY.resolve(set)?, MEMBERS)
}

#[test]
fn raw_lanes_word_swap_groups_and_fill() {
    macro_rules! check {
        ($op:expr,$expected:expr) => {{
            let loaded = load(&RomSetDef {
                entries: &[RomEntry { op: $op, ..ROM }],
                ..SET
            })
            .unwrap();
            assert_eq!(
                &loaded.get(REGION.id).unwrap()[..$expected.len()],
                $expected
            );
        }};
    }
    check!(LoadOp::Raw, b"abcd");
    check!(LoadOp::Byte16Low, b"a.b.c.d.");
    check!(LoadOp::Byte16High, b".a.b.c.d");
    check!(LoadOp::Word16Swap, b"badc");
    check!(LoadOp::Byte32(3), b"...a...b...c...d");
    check!(LoadOp::Group { width: 2, skip: 1 }, b"ab.cd");
    check!(LoadOp::Fill(b'!'), b"!!!!");
}

#[test]
fn continue_and_reload_keep_lane_and_validate_the_whole_file() {
    let regions = load(&RomSetDef {
        entries: &[
            RomEntry {
                op: LoadOp::Byte16Low,
                length: 2,
                ..ROM
            },
            RomEntry {
                op: LoadOp::Continue,
                length: 2,
                offset: 4,
                ..ROM
            },
            RomEntry {
                op: LoadOp::Reload,
                length: 1,
                offset: 8,
                ..ROM
            },
            RomEntry {
                op: LoadOp::Continue,
                length: 3,
                offset: 10,
                ..ROM
            },
        ],
        ..SET
    })
    .unwrap();
    assert_eq!(regions.get(REGION.id).unwrap(), b"a.b.c.d.a.b.c.d.");
}

#[test]
fn reject_orphans_bad_lanes_partial_groups_and_overflow() {
    macro_rules! reject {
        ($entry:expr) => {{
            assert!(
                load(&RomSetDef {
                    entries: &[$entry],
                    ..SET
                })
                .is_err()
            );
        }};
    }
    reject!(RomEntry {
        op: LoadOp::Continue,
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Reload,
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Byte32(4),
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Group { width: 0, skip: 2 },
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Group { width: 3, skip: 0 },
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Byte16High,
        offset: usize::MAX,
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Fill(0),
        offset: 15,
        ..ROM
    });
    reject!(RomEntry {
        region: RegionId::Key,
        ..ROM
    });
}

#[test]
fn both_hashes_and_exact_length_are_required_even_for_named_members() {
    let layout = EMPTY.resolve(&SET).unwrap();
    let named = |data: &[u8]| assemble_regions(&layout, &[("part", data)][..]).unwrap_err();
    assert_eq!(named(b"abc"), RomError::WrongLength("part"));
    assert_eq!(named(b"abcdef"), RomError::WrongLength("part"));
    assert_eq!(named(b"wxyz"), RomError::WrongHash("part"));
    assert_eq!(
        assemble_regions(&layout, &[][..]).unwrap_err(),
        RomError::Missing("part")
    );
    for def in [
        &RomSetDef {
            entries: &[RomEntry { crc32: 1, ..ROM }],
            ..SET
        },
        &RomSetDef {
            entries: &[RomEntry {
                sha1: [0; 20],
                ..ROM
            }],
            ..SET
        },
    ] {
        let layout = EMPTY.resolve(def).unwrap();
        assert_eq!(
            assemble_regions(&layout, &[("part", b"abcd".as_slice())][..]).unwrap_err(),
            RomError::WrongHash("part")
        );
    }
    let renamed = assemble_regions(
        &layout,
        &[("part", b"wxyz".as_slice()), ("clone/part", b"abcd")][..],
    )
    .unwrap();
    assert_eq!(renamed.digest, load(&SET).unwrap().digest);
}

#[test]
fn optional_and_undumped_slots_stay_erased_and_bad_dumps_still_verify() {
    let layout = EMPTY
        .resolve(&RomSetDef {
            entries: &[
                RomEntry {
                    flags: RomFlags::OPTIONAL,
                    ..ALT
                },
                RomEntry {
                    flags: RomFlags::NO_DUMP,
                    offset: 4,
                    ..ROM
                },
                RomEntry {
                    flags: RomFlags::BAD_DUMP,
                    offset: 8,
                    ..ROM
                },
            ],
            ..SET
        })
        .unwrap();
    let regions = assemble_regions(&layout, &MEMBERS[..1]).unwrap();
    assert_eq!(regions.get(REGION.id).unwrap(), b"........abcd....");
}

const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::TestBoard,
    epoch: 1,
    clock: ClockRatio::new(1, 1),
    screen: ScreenSpec {
        width: 1,
        height: 1,
        visible: VisibleRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(1, 1),
        pixel_clock: ClockRatio::new(1, 1),
    },
    dips: &[],
    nvram: &[],
};

#[test]
fn clone_replaces_only_its_lane_and_resolves_shared_bios_and_devices_once() {
    const CLONE: RomSetDef = RomSetDef {
        parent: Some("parent"),
        bios_sets: &["bios"],
        device_sets: &["device"],
        entries: &[RomEntry {
            op: LoadOp::Byte16Low,
            ..ALT
        }],
        ..RomSetDef::empty("clone")
    };
    const REGISTRY: DriverRegistry = DriverRegistry {
        games: &[GameDef {
            title: "Child",
            driver: &DRIVER,
            set: &CLONE,
        }],
        auxiliary: &[
            RomSetDef {
                entries: &[
                    RomEntry {
                        op: LoadOp::Byte16Low,
                        ..ROM
                    },
                    RomEntry {
                        op: LoadOp::Byte16High,
                        ..ALT
                    },
                ],
                ..SET
            },
            RomSetDef {
                entries: &[RomEntry { offset: 8, ..ALT }],
                device_sets: &["device"],
                ..RomSetDef::empty("bios")
            },
            RomSetDef {
                entries: &[RomEntry { offset: 12, ..ALT }],
                ..RomSetDef::empty("device")
            },
        ],
    };
    assert!(REGISTRY.game("bios").is_none());
    assert_eq!(REGISTRY.by_signature(Signature::of(b"abcd")).count(), 0);
    assert_eq!(
        REGISTRY
            .by_signature(Signature::of(b"wxyz"))
            .next()
            .unwrap()
            .set
            .set_name,
        "clone"
    );
    let layout = REGISTRY
        .resolve(REGISTRY.game("clone").unwrap().set)
        .unwrap();
    assert_eq!(layout.sets.len(), 4);
    let regions = assemble_regions(&layout, &MEMBERS[1..]).unwrap();
    assert_eq!(regions.get(REGION.id).unwrap(), b"wwxxyyzzwxyzwxyz");
    assert_ne!(regions.digest, load(&SET).unwrap().digest);
}

#[test]
fn cyclic_or_missing_dependencies_are_errors() {
    const REGISTRY: DriverRegistry = DriverRegistry {
        games: &[],
        auxiliary: &[RomSetDef {
            parent: Some("loop"),
            ..RomSetDef::empty("loop")
        }],
    };
    assert_eq!(
        REGISTRY
            .resolve(&RomSetDef {
                bios_sets: &["missing"],
                ..SET
            })
            .unwrap_err(),
        RomError::UnknownSet("missing")
    );
    assert_eq!(
        REGISTRY.resolve(REGISTRY.set("loop").unwrap()).unwrap_err(),
        RomError::Cycle("loop")
    );
}

#[test]
fn dip_defaults_overrides_and_invalid_masks() {
    const SWITCH: DipSwitch = DipSwitch {
        key: "lives",
        mask: 6,
        default: 4,
        settings: &[
            DipSetting {
                key: "few",
                bits: 0,
            },
            DipSetting {
                key: "many",
                bits: 4,
            },
        ],
    };
    let bank = DipBank {
        switches: &[SWITCH],
    };
    assert_eq!(bank.pack(&[]), Some(4));
    assert_eq!(bank.pack(&[("lives", "few")]), Some(0));
    assert!(bank.accepts(4));
    assert!(!bank.accepts(2));
    assert!(!bank.accepts(8));
    assert_eq!(bank.pack(&[("lives", "unknown")]), None);
    assert_eq!(bank.pack(&[("lives", "many"), ("lives", "few")]), None);
    assert_eq!(
        DipBank {
            switches: &[
                SWITCH,
                DipSwitch {
                    key: "bonus",
                    ..SWITCH
                }
            ]
        }
        .pack(&[]),
        None
    );
    assert_eq!(
        DipBank {
            switches: &[DipSwitch { mask: 2, ..SWITCH }]
        }
        .pack(&[]),
        None
    );
}

#[test]
fn disk_metadata_is_inherited_and_changes_content_identity() {
    const DISK: ChdEntry = ChdEntry {
        name: "drive",
        region: RegionId::Disk,
        sha1: [1; 20],
        kind: ChdKind::HardDisk,
        writable: true,
        flags: RomFlags::NONE,
    };
    const REGISTRY: DriverRegistry = DriverRegistry {
        games: &[],
        auxiliary: &[RomSetDef {
            disks: &[DISK],
            ..RomSetDef::empty("disk_parent")
        }],
    };
    const CLONE: RomSetDef = RomSetDef {
        parent: Some("disk_parent"),
        ..RomSetDef::empty("disk_clone")
    };
    let inherited = REGISTRY.resolve(&CLONE).unwrap();
    let replaced = REGISTRY
        .resolve(&RomSetDef {
            disks: &[ChdEntry {
                sha1: [2; 20],
                ..DISK
            }],
            ..CLONE
        })
        .unwrap();
    assert_eq!(inherited.disks.len(), 1);
    assert!(inherited.disks[0].writable);
    assert_eq!(replaced.disks.len(), 1);
    assert_ne!(
        assemble_regions(&inherited, &[][..]).unwrap().digest,
        assemble_regions(&replaced, &[][..]).unwrap().digest
    );
}
