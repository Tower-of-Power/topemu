// SPDX-License-Identifier: MPL-2.0
//! Synthetic media at the boundary between the table and a launch.

use std::fmt::Write as _;

use sha1::{Digest, Sha1};
use top_content::facts::{
    Accessory, Catalogue, Confidence, Expansion, Fact, N64Facts, N64Hardware, Origin, Pad,
    PsxFacts, Table,
};
use top_content::{ContentId, MediumId, MediumScheme, Profile, import_cooked_iso, n64};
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
    let disc = "cd".repeat(32);
    let valid = row("n64", &hash, "clock = false");
    for bad in [
        row("n64", &hash.to_uppercase(), "clock = true"),
        row("n64", &disc, "save = 'none'"),
        row("psx", &hash, "pad = 'analog'"),
        row("psx", &"é".repeat(32), "pad = 'digital'"),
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
        row("psx", &disc, "pad = 'digital'").replace("single-source", "guess"),
        row("psx", &disc, "pad = 'digital'").replace("source =", "title ="),
        row("n64", &"ff".repeat(20), "save = 'unknown'"),
        row("n64", &"ff".repeat(20), "cic = 9999"),
        row("n64", &"ff".repeat(20), "accessories = ['mouse', 'mouse']"),
    ] {
        let file = format!("version = 1\n{valid}{bad}");
        assert!(Table::load(file.as_bytes()).is_err(), "{bad}");
    }
    assert!(Table::load("version = 2".as_bytes()).is_err());
    assert!(Table::load(std::io::repeat(b' ')).is_err());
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
    for pair in image.chunks_exact_mut(2) {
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
        ("n64.cartridge".into(), vec![5, 2, 1, 1, 0])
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

#[test]
fn the_disc_index_counts_only_discs_and_never_uses_the_set_hash() {
    let fingerprint = import_cooked_iso(&[0; 2048]).unwrap().fingerprint();
    let hash = hex(&fingerprint);
    let published = row(
        "psx",
        &hash,
        "subchannel = true, disc_set = { id = 'pair', number = 1, count = 2 }, pad = 'digital'",
    );
    let catalogue = Catalogue {
        reviewed: table(&published),
        user: table(&row("psx", &hash, "pad = 'analog'")),
    };
    let medium = |role: &str, digest| MediumId {
        role: role.into(),
        scheme: MediumScheme::Fingerprint,
        digest,
        size: 2048,
    };
    let mut content = ContentId {
        profile: Profile::from_key("sony.psx").unwrap(),
        media: vec![
            medium("cartridge", fingerprint),
            medium("disc", [1; 32]),
            medium("disc", fingerprint),
        ],
    };
    let before = content.digest();
    let facts = catalogue.psx(&content, 1);
    assert!(facts.subchannel.unwrap().value);
    assert_eq!(facts.disc_set.unwrap().value.number, 1);
    assert!(matches!(
        facts.disc_set.unwrap().origin,
        Origin::Reviewed { .. }
    ));
    assert_eq!(facts.pad.unwrap().value, Pad::Analog);
    assert_eq!(content.digest(), before);
    assert_eq!(catalogue.psx(&content, 0), PsxFacts::default());
    assert_eq!(catalogue.psx(&content, 2), PsxFacts::default());
    content.media[2].scheme = MediumScheme::Sha256;
    assert_eq!(catalogue.psx(&content, 1), PsxFacts::default());
    content.media[2].scheme = MediumScheme::Fingerprint;
    content.profile = Profile::from_key("sega.mcd").unwrap();
    assert_eq!(catalogue.psx(&content, 1), PsxFacts::default());
}
