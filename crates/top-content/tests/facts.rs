// SPDX-License-Identifier: MPL-2.0
//! Synthetic media at the boundary between the table and a launch.

use std::{fmt::Write as _, fs, path::Path};

use sha1::{Digest, Sha1};
use top_content::facts::{
    Accessory, COLECO_REVIEWED, Catalogue, ColecoController, ColecoFacts, Confidence,
    DiscMembership, Expansion, Fact, N64Facts, N64Hardware, Origin, Pad, PsxFacts, Table,
};
use top_content::{
    ContentId, ImportOptions, MediumId, MediumScheme, Profile, ResidentDisc, StreamOptions,
    import_cooked_iso, import_cue, n64, stream_disc,
};
use top_core::coleco::{BoardKind, EepromPart};
use top_core::n64::{
    Boot, Cic, CivilTime, FlashModel, Launch, Machine, SaveKind, Standard, save_table,
};

fn hex(hash: &[u8]) -> String {
    let mut text = String::new();
    for byte in hash {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

fn row(section: &str, hash: &str, facts: &str) -> String {
    format!(
        r#"
[[{section}]]
hash = "{hash}"
source = "fixture"
confidence = "single-source"
facts = {{ {facts} }}
"#
    )
}

fn table(rows: &str) -> Table {
    Table::load(format!("version = 1\n{rows}").as_bytes()).unwrap()
}

#[test]
fn malformed_rows_never_install_a_partial_table() {
    let hash = "ab".repeat(20);
    let disc = "cd".repeat(20);
    let valid = row("n64", &hash, "clock = false");
    for bad in [
        row("n64", &hash.to_uppercase(), "clock = true"),
        row("n64", &"ff".repeat(32), "save = 'none'"),
        row("n64", &disc, ""),
        row("odyssey2", &hash, "clock = false"),
        row("psx", &"é".repeat(20), "pad = 'digital'"),
        row("psx", &disc, "pad = 'analog'").repeat(2),
        row(
            "psx",
            &disc,
            "disc_set = { id = 'a', number = 1, count = 2, extra = 1 }",
        ),
        row("psx", &disc, "disc_set = 'unknown'"),
        row("psx", &disc, ""),
        row(
            "psx",
            &disc,
            "disc_set = { id = 'a', number = 0, count = 2 }",
        ),
        row(
            "psx",
            &disc,
            "disc_set = { id = 'a', number = 3, count = 2 }",
        ),
        row(
            "psx",
            &disc,
            "disc_set = { id = ' ', number = 1, count = 2 }",
        ),
        row("psx", &disc, "subchannel = true, save = 'sram'"),
        row("psx", &disc, "pad = 'digital'").replace("fixture", "  "),
        row("psx", &disc, "pad = 'digital'").replace("single-source", "unknown"),
        row("psx", &disc, "pad = 'digital'").replace("source =", "title ="),
        row("n64", &"ff".repeat(20), "save = 'unknown'"),
        row("n64", &"ff".repeat(20), "cic = 9999"),
        row("n64", &"ff".repeat(20), "accessories = ['mouse', 'mouse']"),
    ] {
        let file = format!("version = 1\n{valid}{bad}");
        assert!(Table::load(file.as_bytes()).is_err(), "{bad}");
    }
    assert!(Table::load("version = 2".as_bytes()).is_err());
    let mut oversized = vec![b' '; 4 * 1024 * 1024];
    oversized.extend_from_slice("é".as_bytes());
    let error = Table::load(&oversized[..]).unwrap_err();
    assert!(error.to_string().contains("4 MiB"));
}

#[test]
fn identical_hashes_in_two_systems_have_independent_facts() {
    let hash = "ab".repeat(20);
    let cartridge = row("n64", &hash, "clock = true");
    let disc = row("psx", &hash, "pad = 'dual-shock'");
    for rows in [format!("{cartridge}{disc}"), format!("{disc}{cartridge}")] {
        let catalogue = Catalogue {
            reviewed: table(&rows),
            user: Table::default(),
        };
        let digest = [0xab; 20];
        let facts = catalogue.n64_by_sha1(&digest, None, None);
        assert!(facts.clock.unwrap().value);
        assert_eq!(
            catalogue.psx_by_sha1(&digest).pad.unwrap().value,
            Pad::DualShock
        );
    }
}

#[test]
fn family_evidence_wins_over_reviewed_rows_and_user_fields_win_individually() {
    let board = save_table::ENTRIES
        .iter()
        .find(|e| e.cic.is_some())
        .unwrap();
    let hash = hex(&board.sha1);
    let mut catalogue = Catalogue {
        reviewed: table(&row(
            "n64",
            &hash,
            "save = 'sram', cic = 6106, clock = true",
        )),
        user: Table::default(),
    };
    let facts = catalogue.n64_by_sha1(&board.sha1, None, None);
    assert_eq!(facts.save.unwrap().value, board.save);
    assert_eq!(facts.cic.unwrap().value, board.cic.unwrap());
    assert_eq!(
        facts.save.unwrap().origin,
        Origin::Pcb(save_table::SOURCE_COMMIT)
    );

    let facts = catalogue.n64_by_sha1(&board.sha1, Some(SaveKind::Eeprom4k), Some(Cic::Nus6103));
    assert_eq!(facts.save.unwrap().origin, Origin::HomebrewHeader);
    assert_eq!(facts.cic.unwrap().origin, Origin::BootCode);
    catalogue.user = table(&row("n64", &hash, "clock = false, save = 'none'"));
    let facts = catalogue.n64_by_sha1(&board.sha1, Some(SaveKind::Eeprom4k), Some(Cic::Nus6103));
    assert_eq!(facts.save.unwrap().value, SaveKind::None);
    assert_eq!(facts.cic.unwrap().value, Cic::Nus6103);
    assert_eq!(
        facts.clock,
        Some(Fact {
            value: false,
            origin: Origin::User {
                source: "fixture",
                confidence: Confidence::SingleSource,
            },
        })
    );
    let chosen = facts
        .hardware(Some(SaveKind::SramBanked), Some(false))
        .unwrap();
    assert_eq!(chosen.save, SaveKind::SramBanked);
    assert!(!chosen.expansion_pak);
}

#[test]
fn byte_order_and_homebrew_header_follow_the_existing_cartridge_reader() {
    let mut image = [0; 64];
    image[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    image[60..].copy_from_slice(b"EDB\x20");
    let hash = hex(&Sha1::digest(image));
    let catalogue = Catalogue {
        reviewed: table(&row("n64", &hash, "save = 'flash', expansion = 'required'")),
        user: Table::default(),
    };
    let facts = catalogue.n64(&image);
    assert_eq!(facts.expansion.unwrap().value, Expansion::Required);
    assert_eq!(facts.save.unwrap().value, SaveKind::Eeprom16k);
    assert!(facts.hardware(None, None).is_none());
    for pair in image.as_chunks_mut::<2>().0 {
        pair.reverse();
    }
    assert_eq!(catalogue.n64(&n64::in_console_order(&image)), facts);
    assert_eq!(catalogue.n64(&[0; 64]), N64Facts::default());
}

fn identity(wiring: N64Hardware, image: &[u8]) -> [u8; 16] {
    let mut launch = Launch {
        standard: Standard::Ntsc,
        boot: Boot::Direct,
        cartridge: image.into(),
        save: SaveKind::None,
        chip: None,
        clock: false,
        clock_start: CivilTime::Y2000,
        clock_away: None,
        expansion_pak: true,
    };
    wiring.apply(&mut launch);
    Machine::new(launch).unwrap().identity().fingerprint
}

#[test]
fn the_fitted_hardware_alone_binds_states_and_movies() {
    let image = [0; 4096];
    let hash = hex(&Sha1::digest(image));
    let base = row(
        "n64",
        &hash,
        "save = 'mx29l1100', cic = 6102, clock = true, expansion = 'incompatible', accessories = ['rumble-pak']",
    );
    let resolve = |changes: &str, accessories: &[Accessory]| {
        let catalogue = Catalogue {
            reviewed: table(&base),
            user: table(changes),
        };
        let facts = catalogue.n64(&image);
        assert_eq!(facts.accessories.unwrap().value, accessories);
        facts.hardware(None, None).unwrap()
    };
    let wiring = resolve("", &[Accessory::RumblePak]);
    assert_eq!(wiring.save, SaveKind::Flash(FlashModel::Mx29L1100));
    assert_eq!(
        wiring.movie_boot(),
        ("n64.hardware".into(), vec![5, 2, 1, 1, 0])
    );
    let state = identity(wiring, &image);
    let same = resolve(
        &row("n64", &hash, "cic = 7101, accessories = []").replace("fixture", "other"),
        &[],
    );
    assert_eq!(wiring, same);
    assert_eq!(identity(same, &image), state);
    for field in [
        "save = 'mx29l1101b'",
        "cic = 6103",
        "clock = false",
        "expansion = 'optional'",
    ] {
        let changed = resolve(&row("n64", &hash, field), &[Accessory::RumblePak]);
        assert_ne!(changed.movie_boot(), wiring.movie_boot(), "{field}");
        assert_ne!(identity(changed, &image), state, "{field}");
    }
}

#[path = "../../../testroms/disc/chd_fixture.rs"]
mod chd_fixture;

fn program() -> Vec<u8> {
    let mut bytes = Vec::new();
    for frame in 0..8 {
        let mut raw = [0; 2352];
        raw[1..11].fill(0xff);
        raw[12..16].copy_from_slice(&[0, 2, frame, 2]);
        raw[16..24].copy_from_slice(&[1, 2, 8, 3, 1, 2, 8, 3]);
        raw[24] = frame;
        top_disc::mode2::seal_form1(&mut raw);
        bytes.extend(raw);
    }
    bytes
}

fn cue(dir: &Path, name: &str) -> ResidentDisc {
    let path = dir.join(name);
    fs::write(
        &path,
        "FILE \"program.bin\" BINARY\nTRACK 01 MODE2/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    import_cue(&path, &ImportOptions::new()).unwrap()
}

fn content_with(disc: &ResidentDisc) -> ContentId {
    let fingerprint = disc.fingerprint();
    let medium = |role: &str, digest| MediumId {
        role: role.into(),
        scheme: MediumScheme::Fingerprint,
        digest,
        size: u64::from(disc.manifest().lead_out),
    };
    ContentId {
        profile: Profile::from_key("sony.psx").unwrap(),
        media: vec![
            medium("cartridge", fingerprint),
            medium("disc", [1; 32]),
            medium("disc", fingerprint),
        ],
    }
}

#[test]
fn subchannel_changes_the_mounted_identity_but_preserves_the_disc_facts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let raw = program();
    fs::write(path.join("program.bin"), &raw).unwrap();
    let bare = cue(path, "bare.cue");
    fs::write(path.join("one.sbi"), b"SBI\0\x00\x02\x01\x02\x00\x00\x07").unwrap();
    let sbi = cue(path, "one.cue");
    fs::write(
        path.join("two.lsd"),
        [0, 2, 1, 0x41, 1, 1, 0, 0, 7, 0, 0, 2, 1, 0x80, 0x15],
    )
    .unwrap();
    let lsd = cue(path, "two.cue");
    let chd = path.join("three.chd");
    let mut units = Vec::new();
    for sector in raw.as_chunks::<2352>().0 {
        units.extend_from_slice(sector);
        units.extend([1; 96]);
    }
    chd_fixture::synthetic_with_data(
        &chd,
        &[
            "TRACK:1 TYPE:MODE2_RAW SUBTYPE:RW_RAW FRAMES:8 PREGAP:0 PGTYPE:MODE2_RAW PGSUB:NONE POSTGAP:0",
        ],
        &units,
    );
    let embedded = stream_disc(&chd, &ImportOptions::new(), &StreamOptions::default()).unwrap();

    let hash = hex(&Sha1::digest(&raw));
    let catalogue = Catalogue {
        reviewed: table(&row(
            "psx",
            &hash,
            "subchannel = true, disc_set = { id = 'pair', number = 1, count = 2 }, pad = 'analog'",
        )),
        user: Table::default(),
    };
    for disc in [&bare, &sbi, &lsd, &embedded] {
        let facts = catalogue.psx(&content_with(disc), 1, disc);
        assert!(facts.subchannel.unwrap().value);
        assert!(matches!(
            facts.disc_set.unwrap().value,
            DiscMembership::Set {
                number: 1,
                count: 2,
                ..
            }
        ));
        assert_eq!(facts.pad.unwrap().value, Pad::Analog);
    }
    for other in [&sbi, &lsd, &embedded] {
        assert_ne!(other.fingerprint(), bare.fingerprint());
        assert_eq!(
            catalogue.psx(&content_with(&bare), 1, other),
            PsxFacts::default()
        );
    }
}

#[test]
fn the_disc_index_counts_only_matching_disc_media() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("program.bin"), program()).unwrap();
    let disc = cue(dir.path(), "bare.cue");
    let hash = hex(&disc.data_track_raw_sha1().unwrap());
    let mut catalogue = Catalogue {
        reviewed: table(&row(
            "psx",
            &hash,
            "subchannel = true, disc_set = { id = 'pair', number = 1, count = 2 }, pad = 'digital'",
        )),
        user: table(&row("psx", &hash, "pad = 'analog', disc_set = 'none'")),
    };
    let mut content = content_with(&disc);
    let before = content.digest();
    let facts = catalogue.psx(&content, 1, &disc);
    assert!(facts.subchannel.unwrap().value);
    assert_eq!(facts.disc_set.unwrap().value, &DiscMembership::Standalone);
    assert_eq!(facts.pad.unwrap().value, Pad::Analog);
    catalogue.user = Table::default();
    let facts = catalogue.psx(&content, 1, &disc);
    assert!(matches!(
        facts.disc_set.unwrap().origin,
        Origin::Reviewed { .. }
    ));
    assert_eq!(facts.pad.unwrap().value, Pad::Digital);
    assert_eq!(content.digest(), before);
    assert_eq!(catalogue.psx(&content, 0, &disc), PsxFacts::default());
    assert_eq!(catalogue.psx(&content, 2, &disc), PsxFacts::default());
    content.media[2].scheme = MediumScheme::Sha256;
    assert_eq!(catalogue.psx(&content, 1, &disc), PsxFacts::default());
    content.media[2].scheme = MediumScheme::Fingerprint;
    content.profile = Profile::from_key("sega.mcd").unwrap();
    assert_eq!(catalogue.psx(&content, 1, &disc), PsxFacts::default());
    let cooked = import_cooked_iso(&[0; 2048]).unwrap();
    assert_eq!(
        catalogue.psx(&content_with(&cooked), 1, &cooked),
        PsxFacts::default()
    );
}

#[test]
fn coleco_rejects_bad_rows_before_installing_other_systems() {
    let hash = "ab".repeat(20);
    let valid = row("n64", &hash, "clock = false");
    for fields in [
        "",
        "board = 'unknown'",
        "board = 'standard', eeprom = '24c02'",
        "board = 'megacart', eeprom = '24c16'",
        "eeprom = '24c04'",
        "sgm = 'on'",
        "controller = 'mouse'",
        "controller = ['roller', 'hands']",
        "title = 'abc'",
    ] {
        let bad = row("coleco", &hash, fields);
        assert!(
            Table::load(format!("version = 1\n{valid}{bad}").as_bytes()).is_err(),
            "{fields}"
        );
    }
    let one = row("coleco", &hash, "sgm = true");
    let other = row("coleco", &hash.to_uppercase(), "sgm = false");
    assert!(Table::load(format!("version = 1\n{one}{other}").as_bytes()).is_err());
    let catalogue = Catalogue {
        reviewed: table(&format!("{valid}{one}")),
        ..Catalogue::default()
    };
    assert!(catalogue.coleco_by_sha1(&[0xab; 20]).sgm.unwrap().value);
    assert!(
        !catalogue
            .n64_by_sha1(&[0xab; 20], None, None)
            .clock
            .unwrap()
            .value
    );
}

#[test]
fn coleco_uses_the_entire_image_and_keeps_each_winning_source() {
    let mut image = vec![0; 65536];
    let hash = Sha1::digest(&image);
    let key = hex(&hash).to_uppercase();
    let mut catalogue = Catalogue {
        reviewed: table(&row(
            "coleco",
            &key,
            "board = 'activision', eeprom = '24c08', controller = 'roller', sgm = true",
        )),
        user: table(&row("coleco", &key, "sgm = false, eeprom = 'none'")),
    };
    let facts = catalogue.coleco(&image);
    assert_eq!(facts, catalogue.coleco_by_sha1(&hash.into()));
    let reviewed = Origin::Reviewed {
        source: "fixture",
        confidence: Confidence::SingleSource,
    };
    let user = Origin::User {
        source: "fixture",
        confidence: Confidence::SingleSource,
    };
    assert_eq!(
        facts.board,
        Some(Fact {
            value: BoardKind::Activision,
            origin: reviewed
        })
    );
    assert_eq!(
        facts.controller,
        Some(Fact {
            value: ColecoController::Roller,
            origin: reviewed
        })
    );
    assert_eq!(
        facts.eeprom,
        Some(Fact {
            value: None,
            origin: user
        })
    );
    assert_eq!(
        facts.sgm,
        Some(Fact {
            value: false,
            origin: user
        })
    );
    assert_eq!(facts.board_choice().unwrap().eeprom, None);

    // A board correction leaves the part's evidence intact, but a
    // standard board has nowhere to fit it.
    catalogue.user = table(&row("coleco", &key, "board = 'standard'"));
    let corrected = catalogue.coleco(&image);
    assert_eq!(corrected.board.unwrap().origin, user);
    assert_eq!(corrected.eeprom.unwrap().origin, reviewed);
    assert_eq!(corrected.eeprom.unwrap().value, Some(EepromPart::C24c08));
    let choice = corrected.board_choice().unwrap();
    assert_eq!(choice.kind, BoardKind::Standard);
    assert_eq!(choice.eeprom, None);

    catalogue.user = Table::default();
    let original = catalogue.coleco(&image);
    assert_eq!(
        original.board_choice().unwrap().eeprom,
        Some(EepromPart::C24c08)
    );
    assert!(original.sgm.unwrap().value);
    image[65535] = 1;
    assert_eq!(catalogue.coleco(&image), ColecoFacts::default());
}

fn decode_hex(text: &str) -> impl Iterator<Item = u8> + '_ {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    assert!(rest.is_empty());
    pairs
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
}

#[test]
fn coleco_reviewed_controller_requirements_are_release_specific() {
    let catalogue = Catalogue {
        reviewed: Table::load(COLECO_REVIEWED.as_bytes()).unwrap(),
        ..Catalogue::default()
    };
    let lookup = |key: &str| {
        let hash = decode_hex(key).collect::<Vec<_>>().try_into().unwrap();
        catalogue.coleco_by_sha1(&hash)
    };
    for (hash, controller) in [
        (
            "b11de2476f867c7c4efb2977777e12fcb454f10b",
            ColecoController::Roller,
        ),
        (
            "68889d9410be82ce20f1eedfb5861dce4bd270d0",
            ColecoController::SuperAction,
        ),
        (
            "35283c51f448d877625049266c0c4687bf57ab42",
            ColecoController::Steering,
        ),
    ] {
        let facts = lookup(hash);
        assert_eq!(facts.controller.unwrap().value, controller);
        assert_eq!(facts.board_choice().unwrap().kind, BoardKind::Standard);
    }
    // The standard-controller release in the same DAT (line 331).
    assert!(
        lookup("62ca275776e4184032224e61b6d01d0636d7e846")
            .controller
            .is_none()
    );
    assert!(
        lookup("e71953100de29068bec99cd5a828e3b4e8cd008e")
            .sgm
            .unwrap()
            .value
    );
}

#[test]
fn coleco_reviewed_boards_match_the_project_cartridges() {
    let catalogue = Catalogue {
        reviewed: Table::load(COLECO_REVIEWED.as_bytes()).unwrap(),
        ..Catalogue::default()
    };
    let images = include_str!("../../../testroms/coleco/images.txt");
    for (name, kind) in [
        ("banks", BoardKind::MegaCart),
        ("activision", BoardKind::Activision),
    ] {
        let (_, listing) = images.split_once(&format!("image {name} ")).unwrap();
        let mut lines = listing.lines();
        let size = usize::from_str_radix(lines.next().unwrap(), 16).unwrap();
        let mut image = vec![0xff; size];
        for line in lines.take_while(|line| !line.starts_with("image ")) {
            let (offset, data) = line.split_once(' ').unwrap();
            let start = usize::from_str_radix(offset, 16).unwrap();
            for (i, byte) in decode_hex(data).enumerate() {
                image[start + i] = byte;
            }
        }
        let facts = catalogue.coleco(&image);
        assert_eq!(facts.board.unwrap().value, kind);
        assert!(facts.eeprom.is_none());
    }
}
