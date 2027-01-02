// SPDX-License-Identifier: MPL-2.0
//! All media, hashes and directory trees here are constructed by the tests.
use super::*;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
use std::io::Write;
use top_core::arcade::{
    ChdEntry, ChdKind, LoadOp, REGISTRY, RegionId, RomEntry, RomRegion, RomSetDef, test_board::GAME,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    for &(name, bytes) in entries {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn entry(name: &'static str, offset: usize, data: &[u8]) -> RomEntry {
    let Signature {
        sha1,
        crc32,
        length,
    } = Signature::of(data);
    RomEntry {
        name,
        region: RegionId::MainCpu,
        offset,
        length,
        op: LoadOp::Raw,
        sha1,
        crc32,
        flags: RomFlags::NONE,
    }
}
fn registry() -> &'static DriverRegistry {
    static FIXTURE: std::sync::OnceLock<DriverRegistry> = std::sync::OnceLock::new();
    FIXTURE.get_or_init(|| {
        let parent = RomSetDef {
            regions: &[RomRegion {
                id: RegionId::MainCpu,
                length: 16,
                erased: 0,
            }],
            entries: Box::leak(Box::new([
                entry("program", 0, b"main"),
                entry("common", 4, b"both"),
            ])),
            bios_sets: &["bios"],
            device_sets: &["chip"],
            ..RomSetDef::empty("parent")
        };
        let clone = RomSetDef {
            parent: Some("parent"),
            entries: Box::leak(Box::new([entry("program", 0, b"copy")])),
            ..RomSetDef::empty("clone")
        };
        let aux = |name, offset, data: &[u8]| RomSetDef {
            entries: Box::leak(Box::new([entry(name, offset, data)])),
            ..RomSetDef::empty(name)
        };
        let game = |set| GameDef {
            set: Box::leak(Box::new(set)),
            ..GAME
        };
        DriverRegistry {
            games: Box::leak(Box::new([game(parent), game(clone)])),
            auxiliary: Box::leak(Box::new([
                aux("bios", 8, b"boot"),
                aux("chip", 12, b"part"),
            ])),
        }
    })
}
#[test]
fn arcade_marker_must_match_exactly_in_zip_folder_and_seven_zip() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let loose = root.join("test_board");
    fs::create_dir(&loose).unwrap();
    let file = loose.join("test.arc");
    fs::write(&file, b"invalid").unwrap();
    assert!(matches!(
        resolve(&REGISTRY, &file, root, None),
        Err(Error::InvalidMarker)
    ));
    let archive = root.join("other.zip");
    zip(&archive, &[("test.arc", b"unrelated")]);
    assert!(scan(&REGISTRY, &archive).is_none());
    fs::write(&file, MARKER).unwrap();
    zip(&archive, &[("nested/test.arc", MARKER)]);
    let seven = root.join("test.7z");
    let mut writer = ArchiveWriter::new(File::create(&seven).unwrap()).unwrap();
    writer
        .push_archive_entry(ArchiveEntry::new_file("test.arc"), Some(MARKER))
        .unwrap();
    writer.finish().unwrap();
    for path in [&file, &loose, &archive, &seven] {
        assert_eq!(scan(&REGISTRY, path).unwrap().set.set_name, TEST);
        assert!(
            resolve(&REGISTRY, path, root, None)
                .unwrap()
                .members
                .is_empty()
        );
    }
    assert!(scan(&REGISTRY, root).is_none());
}
#[test]
fn arcade_split_clone_uses_parent_firmware_and_device_by_signature() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bios = root.join("firmware");
    fs::create_dir(&bios).unwrap();
    let child = root.join("clone.zip");
    zip(&child, &[("renamed", b"copy")]);
    zip(
        &root.join("parent.zip"),
        &[("program", b"main"), ("shared", b"both")],
    );
    zip(&bios.join("bios.zip"), &[("boot", b"boot")]);
    assert!(matches!(
        resolve(registry(), &child, &bios, None),
        Err(Error::Rom(RomError::Missing("chip")))
    ));
    zip(&root.join("chip.zip"), &[("chip", b"part")]);
    let set = resolve(registry(), &child, &bios, None).unwrap();
    assert_eq!(set.members.len(), 4);
    assert!(set.members.iter().any(|(_, b)| b.as_ref() == b"copy"));
}
#[test]
fn arcade_merged_defaults_to_parent_and_nonmerged_folder_needs_no_siblings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = root.join("parent.zip");
    let entries: [(&str, &[u8]); 4] = [
        ("program", b"main"),
        ("common", b"both"),
        ("bios", b"boot"),
        ("chip", b"part"),
    ];
    let mut merged = entries.to_vec();
    merged.push(("clone/program", b"copy"));
    zip(&parent, &merged);
    let primary = resolve(registry(), &parent, root, None).unwrap();
    assert_eq!(primary.game.set.set_name, "parent");
    let clone = resolve(registry(), &parent, root, Some("clone")).unwrap();
    assert_ne!(primary.members, clone.members);
    fs::remove_file(parent).unwrap();
    let loose = root.join("clone");
    fs::create_dir(&loose).unwrap();
    for (name, data) in entries {
        fs::write(loose.join(name), data).unwrap();
    }
    let program = loose.join("program");
    assert!(matches!(
        resolve(registry(), &loose, root, None),
        Err(Error::Rom(RomError::WrongHash("program")))
    ));
    fs::write(&program, b"x").unwrap();
    assert!(matches!(
        resolve(registry(), &loose, root, None),
        Err(Error::Rom(RomError::WrongLength("program")))
    ));
    fs::write(program, b"copy").unwrap();
    assert_eq!(
        resolve(registry(), &loose, root, None).unwrap().members,
        clone.members
    );
}
#[test]
fn a_set_with_a_cd_rom_has_no_gd_rom_game() {
    let game = REGISTRY.game("sfiii3").unwrap();
    assert!(game.set.disks.iter().all(|d| d.kind == ChdKind::CdRom));
    let set = Resolved {
        game,
        members: Vec::new(),
        disks: Vec::new(),
    };
    assert!(matches!(gd::contents(&REGISTRY, &set), Ok(None)));
}
#[test]
fn the_cd_rom_of_a_set_is_opened_from_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cap-33s-2.chd");
    let cache = dir.path().join("identities");
    let open = |name, disks| {
        let set = Resolved {
            game: REGISTRY.game(name).unwrap(),
            members: Vec::new(),
            disks,
        };
        cd::open(&REGISTRY, &set, Some(&cache))
    };
    let missing = open("sfiii3", vec![dir.path().join("cap-33s-1.chd")]);
    assert!(matches!(missing, Err(Error::MissingDisk("cap-33s-2"))));
    fs::write(&path, b"no image").unwrap();
    let unreadable = open("sfiii3", vec![path.clone()]);
    assert!(matches!(
        unreadable,
        Err(Error::UnreadableDisk("cap-33s-2", _))
    ));
    let track =
        "TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:4 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0";
    crate::disc::chd_fixture::synthetic(&path, &[track], 4);
    let disc = open("sfiii3", vec![path.clone()]).unwrap().unwrap();
    assert!(disc.fingerprint().is_some());
    assert!(disc.tracks()[0].data);
    // The identity stays in the folder of the host for the next start.
    let kept = || fs::read_dir(&cache).unwrap().count();
    assert_eq!(kept(), 1);
    let again = open("sfiii3", vec![path.clone()]).unwrap().unwrap();
    assert_eq!(again.fingerprint(), disc.fingerprint());
    assert_eq!(kept(), 1);
    // Its clone without a disc.
    assert!(open("sfiii3n", vec![path]).unwrap().is_none());
}
/// The header of an image whose SHA-1 is all sevens.
fn chd_header() -> [u8; 124] {
    let mut header = [0u8; 124];
    header[..8].copy_from_slice(b"MComprHD");
    header[8..12].copy_from_slice(&124_u32.to_be_bytes());
    header[12..16].copy_from_slice(&5_u32.to_be_bytes());
    header[32..40].copy_from_slice(&4096_u64.to_be_bytes());
    header[56..60].copy_from_slice(&4096_u32.to_be_bytes());
    header[60..64].copy_from_slice(&512_u32.to_be_bytes());
    header[84..104].fill(7);
    header
}
#[test]
fn a_child_with_a_disc_is_listed_under_its_parent_when_the_disc_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let [parent, clone] = ["parent", "clone"].map(|name| registry().game(name).unwrap());
    let child = RomSetDef {
        disks: Box::leak(Box::new([ChdEntry {
            region: RegionId::Disk,
            name: "drive",
            kind: ChdKind::CdRom,
            flags: RomFlags::NONE,
            sha1: [7; 20],
            writable: false,
        }])),
        ..*clone.set
    };
    let catalog = Box::leak(Box::new(DriverRegistry {
        games: Box::leak(Box::new([
            GameDef {
                set: parent.set,
                ..*parent
            },
            GameDef {
                set: Box::leak(Box::new(child)),
                ..*clone
            },
        ])),
        auxiliary: registry().auxiliary,
    }));
    let archive = root.join("parent.zip");
    let files: [(&str, &[u8]); 5] = [
        ("program", b"main"),
        ("common", b"both"),
        ("clone/program", b"copy"),
        ("bios", b"boot"),
        ("chip", b"part"),
    ];
    zip(&archive, &files);
    let listed = || {
        let sets = merged_games(catalog, &archive).unwrap();
        sets.iter().map(|g| g.set.set_name).collect::<Vec<_>>()
    };
    assert!(listed().is_empty());
    assert_eq!(disk_folders(catalog, &archive, "parent"), [root]);
    for name in ["parent", "clone"] {
        let folder = root.join(name);
        fs::create_dir(&folder).unwrap();
        assert_eq!(disk_folders(catalog, &archive, "parent"), [root, &folder]);
        let mut header = chd_header();
        fs::write(folder.join("drive.chd"), header).unwrap();
        assert_eq!(listed(), ["clone"]);
        let set = resolve(catalog, &archive, root, Some("clone")).unwrap();
        assert_eq!(set.disks, [folder.join("drive.chd")]);
        header[84] = 8;
        fs::write(folder.join("drive.chd"), header).unwrap();
        assert!(listed().is_empty());
        fs::remove_dir_all(folder).unwrap();
    }
    // No child of this archive has a disc.
    assert!(disk_folders(registry(), &archive, "parent").is_empty());
}
#[test]
fn arcade_chd_header_identity_and_clone_search_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let game = registry().game("clone").unwrap();
    let mut layout = registry().resolve(game.set).unwrap();
    layout.disks.push(&ChdEntry {
        region: RegionId::Disk,
        name: "drive",
        kind: ChdKind::HardDisk,
        flags: RomFlags::NONE,
        sha1: [7; 20],
        writable: true,
    });
    assert!(matches!(
        disks(root, game, &layout),
        Err(Error::MissingDisk("drive"))
    ));
    let mut header = chd_header();
    for folder in ["", "parent", "clone"] {
        fs::create_dir_all(root.join(folder)).unwrap();
        let file = root.join(folder).join("drive.chd");
        fs::write(&file, header).unwrap();
        assert_eq!(
            disks(root, game, &layout).unwrap(),
            std::slice::from_ref(&file)
        );
        assert_eq!(fs::read(file).unwrap(), header);
    }
    header[84] = 8;
    fs::write(root.join("clone/drive.chd"), header).unwrap();
    assert!(matches!(
        disks(root, game, &layout),
        Err(Error::WrongDisk("drive"))
    ));
}

#[test]
fn arcade_renamed_program_identifies_game_but_shared_firmware_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("renamed.zip");
    zip(&archive, &[("arbitrary", b"copy")]);
    assert_eq!(scan(registry(), &archive).unwrap().set.set_name, "clone");
    zip(&archive, &[("shared", b"both"), ("bios", b"boot")]);
    assert!(scan(registry(), &archive).is_none());
}

#[test]
fn a_renamed_archive_takes_the_set_of_the_disc_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = registry().game("clone").unwrap();
    let set = |name, disc: Option<(&'static str, u8)>| {
        let disc = disc.map(|(name, digest)| ChdEntry {
            region: RegionId::Disk,
            name,
            kind: ChdKind::CdRom,
            flags: RomFlags::NONE,
            sha1: [digest; 20],
            writable: false,
        });
        GameDef {
            set: Box::leak(Box::new(RomSetDef {
                archive_parent: Some("family"),
                regions: &[RomRegion {
                    id: RegionId::MainCpu,
                    length: 4,
                    erased: 0,
                }],
                entries: Box::leak(Box::new([entry("boot", 0, b"boot")])),
                disks: Box::leak(disc.into_iter().collect::<Box<[_]>>()),
                ..RomSetDef::empty(name)
            })),
            ..*base
        }
    };
    let catalog = |sets: Vec<GameDef>| -> &'static DriverRegistry {
        Box::leak(Box::new(DriverRegistry {
            games: Box::leak(sets.into_boxed_slice()),
            auxiliary: &[],
        }))
    };
    let discs = || {
        vec![
            set("new", Some(("disc-2", 2))),
            set("old", Some(("disc-1", 1))),
        ]
    };
    let both = catalog(discs());
    let archive = root.join("renamed.zip");
    zip(&archive, &[("arbitrary", b"boot")]);
    let listed = || scan(both, &archive).unwrap().set.set_name;
    let disc = |file: &str, digest: u8| {
        let mut header = chd_header();
        header[84..104].fill(digest);
        fs::write(root.join(file), header).unwrap();
    };

    assert_eq!(listed(), "new");
    assert!(matches!(
        resolve(both, &archive, root, None),
        Err(Error::MissingDisk("disc-2"))
    ));
    disc("disc-1.chd", 9);
    assert_eq!(listed(), "new");
    disc("disc-1.chd", 1);
    assert_eq!(listed(), "old");
    let found = resolve(both, &archive, root, None).unwrap();
    assert_eq!(found.game.set.set_name, "old");
    assert_eq!(found.disks, [root.join("disc-1.chd")]);
    disc("disc-2.chd", 2);
    assert_eq!(listed(), "new");
    // With both discs there, a selection still reaches the other set.
    let found = resolve(both, &archive, root, Some("old")).unwrap();
    assert_eq!(found.game.set.set_name, "old");
    assert_eq!(found.disks, [root.join("disc-1.chd")]);

    // The library keeps a row until the archive or one of these folders
    // changes, so they are there before the disc is and with each answer.
    for file in ["disc-1.chd", "disc-2.chd"] {
        fs::remove_file(root.join(file)).unwrap();
    }
    let folders = || disk_folders(both, &archive, listed());
    assert_eq!((listed(), folders()), ("new", vec![root.to_owned()]));
    let folder = root.join("old");
    fs::create_dir(&folder).unwrap();
    let watched = vec![root.to_owned(), folder.clone()];
    assert_eq!((listed(), folders()), ("new", watched.clone()));
    disc("old/disc-1.chd", 1);
    assert_eq!((listed(), folders()), ("old", watched));
    // No other set has these chips, so no disc decides.
    let only = catalog(vec![set("new", Some(("disc-2", 2)))]);
    assert_eq!(scan(only, &archive).unwrap().set.set_name, "new");
    assert!(disk_folders(only, &archive, "new").is_empty());

    // A set without a disc is not the same chips with another disc.
    let mut mixed = discs();
    mixed.push(set("installed", None));
    assert!(scan(catalog(mixed), &archive).is_none());
}

#[test]
fn arcade_mvs_import_requires_verified_cabinet_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bios = root.join("bios");
    fs::create_dir(&bios).unwrap();
    let game = root.join("nam1975.zip");
    zip(&game, &[("synthetic", b"wrong")]);
    assert!(matches!(
        mvs::load(&game, &bios, None),
        Err(Error::Rom(RomError::Missing("neogeo.zip")))
    ));
    for folder in [&bios, root] {
        let file = folder.join("neogeo.zip");
        zip(&file, &[("sp-s2.sp1", &vec![0; 0x2_0000])]);
        assert!(matches!(
            mvs::load(&game, &bios, None),
            Err(Error::Rom(RomError::Missing("MVS BIOS")))
        ));
        fs::remove_file(file).unwrap();
    }
}

#[test]
fn cps2_discovery_requires_local_programs_and_prefers_a_verified_merged_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let driver = REGISTRY.game("ssf2").unwrap().driver;
    let inventory = |name| GameDef {
        title: "Synthetic inventory",
        driver,
        set: registry().game(name).unwrap().set,
    };
    let catalog = Box::leak(Box::new(DriverRegistry {
        games: Box::leak(Box::new([inventory("parent"), inventory("clone")])),
        auxiliary: registry().auxiliary,
    }));

    let folder = root.join("parent");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("renamed"), b"main").unwrap();
    fs::write(folder.join("common"), b"fake").unwrap();
    assert!(scan(catalog, &folder).is_none());
    fs::write(folder.join("common"), b"both").unwrap();
    assert_eq!(scan(catalog, &folder).unwrap().set.set_name, "parent");

    let archive = root.join("PARENT.zip");
    zip(&archive, &[("common", b"both"), ("bios", b"boot")]);
    assert!(scan(catalog, &archive).is_none());
    zip(&archive, &[("renamed", b"copy")]);
    assert_eq!(scan(catalog, &archive).unwrap().set.set_name, "clone");
    zip(
        &archive,
        &[
            ("first", b"main"),
            ("second", b"both"),
            ("clone/first", b"copy"),
            ("firmware", b"boot"),
            ("device", b"part"),
        ],
    );
    assert_eq!(scan(catalog, &archive).unwrap().set.set_name, "parent");
    for (selection, expected) in [(None, "parent"), (Some("clone"), "clone")] {
        let result = resolve(catalog, &archive, root, selection).unwrap();
        assert_eq!(result.game.set.set_name, expected);
    }
}

#[test]
fn cps2_merged_child_needs_its_key_but_can_use_external_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let firmware = root.join("firmware");
    fs::create_dir(&firmware).unwrap();
    let archive = root.join("parent.zip");
    let key = [0x59; 20];
    let child = RomSetDef {
        parent: Some("parent"),
        regions: &[RomRegion {
            id: RegionId::Key,
            length: 32,
            erased: 0,
        }],
        entries: Box::leak(Box::new([
            entry("program", 0, b"copy"),
            RomEntry {
                region: RegionId::Key,
                ..entry("revision.key", 0, &key)
            },
        ])),
        ..RomSetDef::empty("clone")
    };
    let driver = REGISTRY.game("ssf2ud").unwrap().driver;
    let catalog = Box::leak(Box::new(DriverRegistry {
        games: Box::leak(Box::new([
            GameDef {
                driver,
                ..*registry().game("parent").unwrap()
            },
            GameDef {
                title: "Synthetic child",
                driver,
                set: Box::leak(Box::new(child)),
            },
        ])),
        auxiliary: registry().auxiliary,
    }));
    let mut files = vec![
        ("main", b"main".as_slice()),
        ("shared", b"both"),
        ("clone/program", b"copy"),
    ];
    zip(&archive, &files);
    assert!(merged_games(catalog, &archive).unwrap().is_empty());
    files.push(("clone/revision.key", &key));
    zip(&archive, &files);
    let children = merged_games(catalog, &archive).unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].set.set_name, "clone");
    zip(&root.join("bios.zip"), &[("bios", b"boot")]);
    let launch = || resolve(catalog, &archive, &firmware, Some("clone"));
    assert!(matches!(
        launch(),
        Err(Error::Rom(RomError::Missing("chip")))
    ));
    zip(&firmware.join("chip.zip"), &[("chip", b"part")]);
    let resolved = launch().unwrap();
    assert_eq!(resolved.members.len(), 5);
    assert_eq!(resolved.game.set.set_name, "clone");
}

#[test]
fn cps2_phoenix_names_cannot_claim_unrelated_media_or_supply_missing_devices() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["ssf2ud", "progearud"] {
        let archive = root.join(format!("{name}.zip"));
        zip(&archive, &[("phoenix.key", &[0x59; 20])]);
        assert!(scan(&REGISTRY, &archive).is_none());
        assert!(matches!(
            resolve(&REGISTRY, &archive, root, None),
            Err(Error::Rom(RomError::Missing("dl-1425.bin")))
        ));
        let folder = root.join(name);
        fs::create_dir(&folder).unwrap();
        assert!(scan(&REGISTRY, &folder).is_none());
    }
}

#[test]
fn cps2_split_inventory_requires_the_production_device_from_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bios = root.join("bios");
    fs::create_dir(&bios).unwrap();
    let archive = root.join("SSF2.zip");
    zip(&archive, &[("nested/dsp", &[0; 20])]);
    assert!(scan(&REGISTRY, &archive).is_none());
    assert!(matches!(
        resolve(&REGISTRY, &archive, &bios, Some("ssf2u")),
        Err(Error::Rom(RomError::Missing("dl-1425.bin")))
    ));
    let device = bios.join("qsound.zip");
    zip(&device, &[("dl-1425.bin", &[0; 0x2000])]);
    assert!(support_archive(&device));
    assert!(scan(&REGISTRY, &device).is_none());
    assert!(matches!(
        resolve(&REGISTRY, &archive, &bios, Some("ssf2u")),
        Err(Error::Rom(RomError::WrongLength("dl-1425.bin")))
    ));
    assert!(matches!(
        resolve(&REGISTRY, &archive, &bios, Some("sfa")),
        Err(Error::UnknownSet(_))
    ));
    let inventory = Resolved {
        game: REGISTRY.game("ssf2").unwrap(),
        members: vec![(0, Arc::from([89; 20]))],
        disks: Vec::new(),
    };
    assert!(!format!("{inventory:?}").contains("89, 89, 89"));
}

#[test]
fn cps3_archive_ancestry_never_inherits_a_disc_or_an_installed_chip() {
    for (name, parent, chips, discs) in [
        ("sfiii3", None, 0, 1),
        ("sfiii3n", Some("sfiii3"), 40, 0),
        ("jojoba", None, 32, 0),
        ("jojobar1", Some("jojoba"), 0, 1),
        ("redearth", None, 0, 1),
        ("redearthn", Some("redearth"), 22, 0),
        ("sfiiin", Some("sfiii"), 22, 0),
        ("sfiii2n", Some("sfiii2"), 32, 0),
        ("jojon", Some("jojo"), 26, 0),
    ] {
        let game = REGISTRY.game(name).unwrap();
        let layout = REGISTRY.resolve(game.set).unwrap();
        assert_eq!(game.set.archive_parent, parent);
        assert_eq!(layout.sets.len(), 1);
        assert_eq!(layout.loads().len(), chips + 1);
        assert_eq!(layout.disks.len(), discs);
        let mut sockets = std::collections::BTreeSet::new();
        for (i, load) in layout.loads().iter().enumerate() {
            assert!(sockets.insert(load.entry.region));
            assert_eq!(load.entry.op, LoadOp::Raw);
            let signature = load.signature.unwrap();
            assert_eq!(signature.length, if i == 0 { 0x8_0000 } else { 0x20_0000 });
            assert_ne!(signature.crc32, 0);
            assert_ne!(signature.sha1, [0; 20]);
        }
        assert!(
            layout
                .disks
                .iter()
                .all(|d| d.kind == ChdKind::CdRom && !d.writable)
        );
    }
}

#[test]
fn archive_parent_finds_renamed_members_across_split_merged_and_seven_zip_sets() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = registry().game("parent").unwrap();
    let child = Box::leak(Box::new(RomSetDef {
        archive_parent: Some("parent"),
        regions: parent.set.regions,
        entries: Box::leak(Box::new([
            entry("socket-a", 0, b"copy"),
            entry("socket-b", 4, b"both"),
        ])),
        ..RomSetDef::empty("preinstalled")
    }));
    let sets = Box::leak(Box::new(DriverRegistry {
        games: Box::leak(Box::new([
            GameDef { set: child, ..GAME },
            GameDef {
                title: parent.title,
                driver: parent.driver,
                set: parent.set,
            },
        ])),
        auxiliary: registry().auxiliary,
    }));
    let merged = root.join("parent.zip");
    let split = root.join("preinstalled.zip");
    zip(&merged, &[("shared", b"both")]);
    zip(&split, &[("renamed", b"copy")]);
    let first = resolve(sets, &split, root, None).unwrap();
    assert_eq!(first.members.len(), 2);
    zip(&merged, &[("shared", b"both"), ("child/renamed", b"copy")]);
    let second = resolve(sets, &merged, root, Some("preinstalled")).unwrap();
    assert_eq!(first.members, second.members);
    fs::remove_file(merged).unwrap();
    let seven = root.join("preinstalled.7z");
    let mut writer = ArchiveWriter::new(File::create(&seven).unwrap()).unwrap();
    for (name, part) in [("a", &b"copy"[..]), ("b", &b"both"[..])] {
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(part))
            .unwrap();
    }
    writer.finish().unwrap();
    assert_eq!(
        first.members,
        resolve(sets, &seven, root, None).unwrap().members
    );
    let loose = root.join("preinstalled");
    fs::create_dir(&loose).unwrap();
    fs::write(loose.join("socket-a"), b"copy").unwrap();
    fs::write(loose.join("socket-b"), b"both").unwrap();
    assert_eq!(
        first.members,
        resolve(sets, &loose, root, None).unwrap().members
    );
}

#[test]
fn cps3_marker_needs_exact_bytes_and_cannot_supply_a_retail_cartridge() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("cps3_test.arc");
    fs::write(&path, b"cps3_test").unwrap();
    assert!(matches!(
        resolve(&REGISTRY, &path, root, None),
        Err(Error::InvalidMarker)
    ));
    let archive = root.join("renamed.zip");
    zip(&archive, &[("board.arc", CPS3_MARKER)]);
    let set = resolve(&REGISTRY, &archive, root, None).unwrap();
    assert_eq!(set.game.set.set_name, "cps3_test");
    assert!(set.members.is_empty());
    assert!(resolve(&REGISTRY, &archive, root, Some("sfiii3n")).is_err());
    zip(
        &archive,
        &[("test.arc", MARKER), ("other.arc", CPS3_MARKER)],
    );
    assert!(scan(&REGISTRY, &archive).is_none());
}

#[test]
fn arcade_large_merged_zip_selects_parent_and_clone_after_unrelated_namesakes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parent.zip");
    let names = (0..=MAX_ROM_CANDIDATES)
        .map(|n| format!("sibling{n}/program"))
        .collect::<Vec<_>>();
    let mut files = names
        .iter()
        .map(|name| (name.as_str(), b"junk".as_slice()))
        .collect::<Vec<_>>();
    let repeated = (0..=MAX_ROM_CANDIDATES)
        .map(|n| format!("sibling{n}/common"))
        .collect::<Vec<_>>();
    files.extend(
        repeated
            .iter()
            .map(|name| (name.as_str(), b"both".as_slice())),
    );
    files.extend([
        ("parent-renamed", b"main".as_slice()),
        ("clone/program", b"copy"),
        ("other/common", b"both"),
        ("bios", b"boot"),
        ("chip", b"part"),
    ]);
    zip(&path, &files);
    let children = merged_games(registry(), &path).unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].set.set_name, "clone");
    for (selection, expected) in [(None, b"main"), (Some("clone"), b"copy")] {
        let set = resolve(registry(), &path, dir.path(), selection).unwrap();
        assert_eq!(set.members.len(), 4);
        assert!(set.members.iter().any(|(_, b)| b.as_ref() == expected));
    }
    files.retain(|(name, _)| *name != "clone/program");
    zip(&path, &files);
    assert!(merged_games(registry(), &path).unwrap().is_empty());
    assert!(matches!(
        resolve(registry(), &path, dir.path(), Some("clone")),
        Err(Error::Rom(RomError::WrongHash("program")))
    ));
}

#[test]
fn arcade_merged_seven_zip_discovers_and_loads_a_complete_child() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parent.7z");
    let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
    writer.set_content_methods(vec![sevenz_rust2::EncoderMethod::COPY.into()]);
    for index in 0..2 * MAX_ROM_CANDIDATES {
        let name = format!("other{index}/socket");
        let bytes = if index % 2 == 0 { b"junk" } else { b"both" };
        writer
            .push_archive_entry(ArchiveEntry::new_file(&name), Some(bytes.as_slice()))
            .unwrap();
    }
    for (name, data) in [
        ("program", b"main"),
        ("clone/program", b"copy"),
        ("common", b"both"),
        ("bios", b"boot"),
        ("chip", b"part"),
    ] {
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(data.as_slice()))
            .unwrap();
    }
    writer.finish().unwrap();
    let children = merged_games(registry(), &path).unwrap();
    assert_eq!(children.len(), 1);
    let name = children[0].set.set_name;
    assert_eq!(name, "clone");
    let set = resolve(registry(), &path, dir.path(), Some(name)).unwrap();
    assert!(set.members.iter().any(|(_, b)| b.as_ref() == b"copy"));
}

#[test]
fn arcade_anonymous_set_requires_all_local_program_sockets() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("unrelated.zip");
    let game = registry().game("parent").unwrap();
    let only = Box::leak(Box::new(DriverRegistry {
        games: std::slice::from_ref(game),
        auxiliary: registry().auxiliary,
    }));
    zip(&archive, &[("common", b"both"), ("bios", b"boot")]);
    assert!(scan(only, &archive).is_none());
    zip(&archive, &[("common", b"both"), ("renamed", b"main")]);
    assert_eq!(scan(only, &archive).unwrap().set.set_name, "parent");
}

#[test]
fn arcade_bios_and_device_archives_are_not_cartridges() {
    for name in [
        "NEOGEO.ZIP",
        "neogeo.rar",
        "aes.7z",
        "ng_mv1.zip",
        "qsound.zip",
        "qsound_hle.zip",
    ] {
        assert!(support_archive(Path::new(name)), "{name}");
    }
    for name in ["samsho2.zip", "sf2m7.zip", "aes.md"] {
        assert!(!support_archive(Path::new(name)), "{name}");
    }
}
