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
    check!(LoadOp::Word32Swap(0), b"ba..dc..");
    check!(LoadOp::Word32Swap(2), b"..ba..dc");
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
fn skipped_bytes_are_verified_but_never_placed() {
    const ENTRIES: &[RomEntry] = &[
        RomEntry {
            op: LoadOp::Word32Swap(2),
            length: 2,
            ..ROM
        },
        RomEntry {
            op: LoadOp::Skip,
            length: 2,
            offset: usize::MAX,
            ..ROM
        },
        RomEntry {
            op: LoadOp::Reload,
            length: 4,
            offset: 8,
            ..ROM
        },
    ];
    const TAIL: RomSetDef = RomSetDef {
        entries: ENTRIES,
        ..SET
    };
    let regions = load(&TAIL).unwrap();
    assert_eq!(regions.get(REGION.id).unwrap(), b"..ba......ba..dc");
    let layout = EMPTY.resolve(&TAIL).unwrap();
    let tampered: &[(&str, &[u8])] = &[("part", b"abcx")];
    assert_eq!(
        assemble_regions(&layout, tampered).unwrap_err(),
        RomError::WrongHash("part")
    );
    let short: &[(&str, &[u8])] = &[("part", b"ab")];
    assert_eq!(
        assemble_regions(&layout, short).unwrap_err(),
        RomError::WrongLength("part")
    );
}

#[test]
fn a_clone_replaces_one_swapped_lane() {
    const CLONE: RomSetDef = RomSetDef {
        parent: Some("parent"),
        entries: &[RomEntry {
            op: LoadOp::Word32Swap(2),
            ..ALT
        }],
        ..RomSetDef::empty("clone")
    };
    const REGISTRY: DriverRegistry = DriverRegistry {
        games: &[],
        auxiliary: &[RomSetDef {
            entries: &[
                RomEntry {
                    op: LoadOp::Word32Swap(0),
                    ..ROM
                },
                RomEntry {
                    op: LoadOp::Word32Swap(2),
                    ..ROM
                },
            ],
            ..SET
        }],
    };
    let layout = REGISTRY.resolve(&CLONE).unwrap();
    let regions = assemble_regions(&layout, MEMBERS).unwrap();
    assert_eq!(regions.get(REGION.id).unwrap(), b"baxwdczy........");
}

#[test]
fn reject_orphans_bad_lanes_partial_groups_and_overflow() {
    macro_rules! reject {
        ($($entry:expr),+) => {{
            assert!(
                load(&RomSetDef {
                    entries: &[$($entry),+],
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
        op: LoadOp::Skip,
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Byte32(4),
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Word32Swap(1),
        ..ROM
    });
    reject!(RomEntry {
        op: LoadOp::Word32Swap(4),
        ..ROM
    });
    // The second halfword has no room.
    reject!(RomEntry {
        op: LoadOp::Word32Swap(2),
        offset: 12,
        ..ROM
    });
    // The whole file is even, its first part is not.
    reject!(
        RomEntry {
            op: LoadOp::Word32Swap(0),
            length: 3,
            ..ROM
        },
        RomEntry {
            op: LoadOp::Skip,
            length: 1,
            ..ROM
        }
    );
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

    // The bytes that a board takes from the disk are part of the identity too.
    let load = || assemble_regions(&inherited, &[][..]).unwrap();
    let with = |bytes: &[u8]| load().with_disk_contents(RegionId::Disk, bytes.into());
    let loaded = with(b"game").unwrap();
    assert_eq!(loaded.disk_contents(RegionId::Disk), Some(&b"game"[..]));
    assert!(loaded.assembled_from(&inherited));
    assert!(!loaded.assembled_from(&replaced));
    assert_ne!(loaded.digest, load().digest);
    assert_ne!(loaded.digest, with(b"gamf").unwrap().digest);
    assert!(load().disk_contents(RegionId::Disk).is_none());
    let twice = loaded.with_disk_contents(RegionId::Disk, [].into());
    assert_eq!(twice.err(), Some(RomError::UnknownRegion(RegionId::Disk)));
    let absent = load().with_disk_contents(RegionId::MainCpu, [].into());
    assert_eq!(
        absent.err(),
        Some(RomError::UnknownRegion(RegionId::MainCpu))
    );
}

/// A recipe at 1/131072 of its size, loaded, and what its sockets hold. The
/// EEPROM keeps its size. Each byte has the number of its socket in the five
/// high bits and its place modulo 8 in the others.
fn psikyo_scaled(
    recipe: RomSetDef,
) -> (
    LoadedRegions,
    alloc::vec::Vec<(&'static str, alloc::vec::Vec<u8>)>,
) {
    use alloc::{boxed::Box, vec, vec::Vec};
    let small = |size: usize| {
        if size < 0x2_0000 { size } else { size >> 17 }
    };
    let mut regions = recipe.regions.to_vec();
    for region in &mut regions {
        region.length = small(region.length);
    }
    let mut entries = recipe.entries.to_vec();
    let mut sockets = Vec::new();
    for (number, entry) in (0_u8..).zip(&mut entries) {
        entry.offset = small(entry.offset & !2) | entry.offset & 2;
        entry.length = small(entry.length);
        let bytes: Vec<u8> = (0..8)
            .cycle()
            .take(entry.length)
            .map(|place| number << 3 | place)
            .collect();
        let sig = Signature::of(&bytes);
        entry.crc32 = sig.crc32;
        entry.sha1 = sig.sha1;
        sockets.push((entry.name, bytes));
    }
    let members: Vec<_> = sockets.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..recipe
    }));
    let layout = Layout::new(vec![set]).unwrap();
    (assemble_regions(&layout, &members[..]).unwrap(), sockets)
}

/// Pairs of sockets from number 2 on fill these graphics without a hole.
fn psikyo_pairs(graphics: &[u8], length: usize) {
    for (low, pair) in (2_u8..).step_by(2).zip(graphics.chunks_exact(length)) {
        let [low, high] = [low << 3, (low + 1) << 3];
        assert_eq!(
            pair[..8],
            [
                low,
                low | 1,
                high,
                high | 1,
                low | 2,
                low | 3,
                high | 2,
                high | 3
            ]
        );
    }
}

#[test]
fn psikyo_sockets_fill_their_lanes() {
    use romset::psikyo_sh2::S1945II;
    let registry = DriverRegistry {
        games: &[],
        auxiliary: &[S1945II],
    };
    let layout = registry.resolve(registry.set("s1945ii").unwrap()).unwrap();
    assert_eq!(layout.loads().len(), 12);
    assert_eq!(layout.loads()[0].entry.crc32, 0x4c0f_e85e);

    let (loaded, sockets) = psikyo_scaled(S1945II);
    let get = |id| loaded.get(id).unwrap();
    assert_eq!(get(RegionId::MainCpu), [1, 0, 9, 8, 3, 2, 11, 10]);
    let graphics = get(RegionId::Graphics);
    assert_eq!(graphics.len(), 0x100);
    psikyo_pairs(graphics, 0x40);
    assert_eq!(get(RegionId::Samples), sockets[10].1);
    assert_eq!(get(RegionId::NvramDefault), sockets[11].1);
}

#[test]
fn psikyo_ps4_sockets_have_the_lanes_of_ps3_v1() {
    use romset::psikyo_sh2::HOTDEBUT;
    let (loaded, sockets) = psikyo_scaled(HOTDEBUT);
    let get = |id| loaded.get(id).unwrap();
    assert_eq!((sockets[0].0, sockets[1].0), ("2.u22", "1.u23"));
    assert_eq!(get(RegionId::MainCpu), [1, 0, 9, 8, 3, 2, 11, 10]);
    let graphics = get(RegionId::Graphics);
    assert_eq!(graphics.len(), 0xc0);
    psikyo_pairs(graphics, 0x40);
    assert_eq!(get(RegionId::Samples), sockets[8].1);
    // No image of this EEPROM is published.
    assert_eq!(get(RegionId::NvramDefault), [0; 0x100]);
}

#[test]
fn empty_sockets_of_ps5v2_read_0_and_each_seed_has_its_own_order() {
    use romset::psikyo_sh2::{DRAGNBLZ, GNBARICH, MJGTASTE, TGM2};
    for (recipe, hole, filled, swapped) in [
        (DRAGNBLZ, 0x20, 0x140, true),
        (GNBARICH, 0xc0, 0x80, false),
        (MJGTASTE, 0x20, 0x80, true),
        (TGM2, 0x60, 0x100, false),
    ] {
        let name = recipe.set_name;
        let (loaded, sockets) = psikyo_scaled(recipe);
        let graphics = loaded.get(RegionId::Graphics).unwrap();
        assert_eq!(graphics.len(), 0x160, "{name}");
        assert!(graphics[..hole].iter().all(|&byte| byte == 0), "{name}");
        let chips = &graphics[hole..hole + filled];
        assert!(chips.iter().all(|&byte| byte >= 16), "{name}");
        psikyo_pairs(chips, 0x20);
        // U58 and U59 are empty on Gunbarich, and U8 to U59 on G-Taste.
        let rest = &graphics[hole + filled..];
        assert!(rest.iter().all(|&byte| byte == 0), "{name}");

        let (chip, seed) = (sockets.last().unwrap(), loaded.get(RegionId::NvramDefault));
        let mut expected = chip.1.clone();
        if swapped {
            expected.chunks_exact_mut(2).for_each(<[u8]>::reverse);
        }
        assert_eq!(seed.unwrap(), expected, "{name}");
        assert_ne!(expected[0], expected[1]);
    }
}

#[test]
fn psikyo_diagnostic_program_matches_its_socket() {
    use romset::psikyo_sh2::{DIAGNOSTIC, diagnostic_program};
    let program = diagnostic_program();
    let registry = DriverRegistry {
        games: &[],
        auxiliary: &[DIAGNOSTIC],
    };
    let set = registry.set("psikyo_sh2_diag").unwrap();
    let layout = registry.resolve(set).unwrap();
    assert_eq!(layout.loads()[0].signature, Some(Signature::of(&program)));
    let members = [("program", program.as_slice())];
    let loaded = assemble_regions(&layout, &members[..]).unwrap();
    let main = loaded.get(RegionId::MainCpu).unwrap();
    assert_eq!(main[..program.len()], program);
    assert!(main[program.len()..].iter().all(|&byte| byte == 0xff));
}

#[test]
fn midway_complete_recipes_and_pic_audit() {
    use romset::midway::{MK, MK2, MK3, MKLA4, PIC, PIC_LEN, UMK3};
    let registry = DriverRegistry {
        games: &[],
        auxiliary: &[MK, MKLA4, MK2, MK3, UMK3],
    };
    assert_eq!(MKLA4.archive_parent, Some("mk"));
    assert_eq!(MKLA4.parent, None);
    for (name, count, first) in [
        ("mk", 17, 0xf499_0bf2),
        ("mkla4", 17, 0x29af_348f),
        ("mk2", 20, 0xcf10_0a75),
        ("mk3", 27, 0x9e34_4401),
        ("umk3", 27, 0x712b_4db6),
    ] {
        let set = registry.set(name).unwrap();
        let layout = registry.resolve(set).unwrap();
        assert_eq!(layout.sets.len(), 1);
        assert_eq!(layout.loads().len(), count);
        let loads = layout.loads();
        assert_eq!(loads[0].entry.crc32, first);
        assert_eq!(loads[0].entry.op, LoadOp::Byte16Low);
        assert_eq!(loads[1].entry.op, LoadOp::Byte16High);
        let pic = loads.iter().find(|l| l.entry.region == PIC);
        match name {
            "mk3" => assert!(pic.unwrap().signature.is_none()),
            "umk3" => {
                let sig = pic.unwrap().signature.unwrap();
                assert_eq!((sig.length, sig.crc32), (PIC_LEN, 0x4f42_5218));
                assert_eq!(pic.unwrap().entry.name, "463_mk3_ultimate.u64");
            }
            _ => assert!(pic.is_none()),
        }
        check_midway_lanes(set);
    }
}

// Use one synthetic byte per 64 KiB of socket capacity. Preserve every
// lane and continuation and reduce base addresses by the same factor.
fn check_midway_lanes(set: &'static RomSetDef) {
    use RegionId::{AudioCpu, Graphics, MainCpu, Samples};
    use alloc::{boxed::Box, vec, vec::Vec};
    use romset::midway::PIC;
    struct Sockets(Vec<(&'static str, Vec<u8>)>);
    impl MemberSource for Sockets {
        fn find(&self, name: &str, _: Signature) -> Option<&[u8]> {
            self.0
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, b)| b.as_slice())
        }
    }
    let mut sockets = Sockets(Vec::new());
    let mut entries = set.entries.to_vec();
    for entry in &mut entries {
        if entry.region != PIC {
            entry.offset >>= 16;
            entry.length >>= 16;
        }
        if entry.op != LoadOp::Reload && !entry.flags.contains(RomFlags::NO_DUMP) {
            let bytes = vec![u8::try_from(sockets.0.len() + 1).unwrap(); entry.length];
            let sig = Signature::of(&bytes);
            entry.crc32 = sig.crc32;
            entry.sha1 = sig.sha1;
            sockets.0.push((entry.name, bytes));
        }
    }
    let mut regions = set.regions.to_vec();
    for region in &mut regions {
        if region.id != PIC {
            region.length >>= 16;
        }
    }
    let scaled = Box::leak(Box::new(RomSetDef {
        entries: Box::leak(entries.into_boxed_slice()),
        regions: Box::leak(regions.into_boxed_slice()),
        ..*set
    }));
    let layout = Layout::new(vec![scaled]).unwrap();
    let loaded = assemble_regions(&layout, &sockets).unwrap();
    let get = |id| loaded.get(id).unwrap();
    assert_eq!(&get(MainCpu)[..4], &[1, 2, 1, 2]);
    let gfx = get(Graphics);
    let sound = get(AudioCpu);
    match set.set_name {
        "mk" | "mkla4" => {
            assert_eq!(sound, [0, 3, 3, 3, 3]);
            assert_eq!(
                get(Samples),
                [4, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 5, 5, 5, 5]
            );
            if set.set_name == "mkla4" {
                assert_eq!(gfx.len(), 128);
                for i in 0..12 {
                    assert_eq!(gfx[i * 8], u8::try_from(6 + i).unwrap());
                }
            } else {
                assert_eq!(&gfx[..4], &[6, 7, 8, 9]);
                assert_eq!(&gfx[64..68], &[14, 15, 16, 17]);
            }
        }
        "mk2" => {
            for (i, pair) in sound.chunks_exact(32).enumerate() {
                assert_eq!(pair[..16], pair[16..]);
                assert_eq!(pair[..2], [u8::try_from(i + 3).unwrap(), 255]);
            }
            assert_eq!(&gfx[128..132], &[17, 18, 19, 20]);
        }
        "mk3" | "umk3" => {
            assert_eq!(&sound[32..36], &[4, 255, 4, 255]);
            if set.set_name == "mk3" {
                assert_eq!(&gfx[256..260], &[23, 24, 25, 26]);
                assert!(get(PIC).iter().all(|&b| b == 255));
            } else {
                assert_eq!(&gfx[256..320], &[0; 64]);
                assert_eq!(&gfx[320..324], &[24, 25, 26, 27]);
                assert_eq!(get(PIC)[0], 7);
            }
        }
        _ => unreachable!(),
    }
}
