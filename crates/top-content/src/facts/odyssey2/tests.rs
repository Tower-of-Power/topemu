// SPDX-License-Identifier: MPL-2.0
//! Published identities and synthetic programs only.

use super::*;
use crate::facts::{Confidence, Table};
use top_core::odyssey2::{CARTRIDGE_SPEECH_LEN, CHESS_CONSOLE_ROM_SHA1, CHESS_ROM_SHA1};

fn reviewed() -> Catalogue {
    Catalogue {
        reviewed: Table::load(ODYSSEY2_REVIEWED.as_bytes()).unwrap(),
        ..Catalogue::default()
    }
}

fn hash(key: &str) -> [u8; 20] {
    assert_eq!(key.len(), 40);
    std::array::from_fn(|i| u8::from_str_radix(&key[2 * i..2 * i + 2], 16).unwrap())
}

fn row(key: &str, fields: &str) -> String {
    format!(
        r#"
[[odyssey2]]
hash = "{key}"
source = "Synthetic cartridge"
confidence = "single-source"
facts = {{ {fields} }}
"#
    )
}

fn load(rows: &str) -> std::io::Result<Table> {
    Table::load(format!("version = 1\n{rows}").as_bytes())
}

#[test]
fn odyssey2_reviewed_programs_match_the_board_inventory() {
    let catalogue = reviewed();
    let rows = &catalogue.reviewed.odyssey2;
    assert_eq!(rows.len(), 159);
    let mut releases = 0;
    let mut voice = 0;
    let mut enhanced = 0;
    let mut required = 0;
    for (key, entry) in rows {
        let facts = catalogue.odyssey2_by_sha1(key);
        assert_eq!(facts.board.map(|f| f.value), entry.facts.board);
        assert_eq!(facts.size.unwrap().value, entry.facts.size.unwrap());
        if let Some(list) = facts.releases {
            assert!(!list.value.is_empty());
            releases += list.value.len();
        }
        if facts.voice.is_some_and(|f| f.value) {
            voice += 1;
        }
        match facts.plus.map(|f| f.value) {
            Some(VideopacPlus::Enhanced) => enhanced += 1,
            Some(VideopacPlus::Required) => required += 1,
            _ => {}
        }
    }
    assert_eq!((releases, voice, enhanced, required), (178, 9, 21, 5));
    // The alternate 8 KiB image has no verified board.
    let alt = catalogue.odyssey2_by_sha1(&hash("21931ab2b959ed532be36563cc84297fb53c8a21"));
    assert!(alt.board.is_none());
    assert_eq!(alt.size.unwrap().value, 8192);
}

#[test]
fn odyssey2_shared_program_preserves_each_market_and_standard() {
    use Odyssey2Region::{Brazil, Europe, Usa};
    let catalogue = reviewed();
    let facts = catalogue.odyssey2_by_sha1(&hash("29d078f587be2afa4612800c64a5af72705e5681"));
    let releases = facts.releases.unwrap().value;
    assert_eq!(releases.len(), 2);
    for (region, serial, video) in [
        (Usa, "AJ9400", VideoStandard::Ntsc),
        (Europe, "1", VideoStandard::Pal),
    ] {
        let release = releases.iter().find(|r| r.region == region).unwrap();
        assert_eq!(release.serial.as_deref(), Some(serial));
        assert_eq!(release.region.video_standard(), video);
    }
    let brazil = catalogue.odyssey2_by_sha1(&hash("e0aa46211967c880bf7ff39836fe5e73c0302460"));
    let release = &brazil.releases.unwrap().value[0];
    assert_eq!(release.region, Brazil);
    assert_eq!(release.region.video_standard(), VideoStandard::PalM);
    assert_eq!(release.serial.as_deref(), Some("06 AV 9475"));
    assert_eq!(facts.plus, None);
    assert_eq!(facts.voice, None);
}

#[test]
fn odyssey2_standard_banks_and_special_boards_use_program_size() {
    let catalogue = reviewed();
    for (key, size, board) in [
        (
            "29d078f587be2afa4612800c64a5af72705e5681",
            2048,
            Board::Standard,
        ),
        (
            "01dd021a1bcdafb58cb2bcca051934f05e978c53",
            4096,
            Board::Standard,
        ),
        (
            "b446a2730aefafe71394dbb9850d43c5cf01d367",
            8192,
            Board::Standard,
        ),
        (
            "e9a8996c4fb87120d8620ab8876b90ddb48335db",
            4096,
            Board::DataReadable,
        ),
        (
            "42ad0c57bd16b7f24c242f60b5c0e9988d8dfba8",
            12288,
            Board::DecodesA10,
        ),
        (
            "66837bbd0b9df12c89215f533a1ec8b5a42d5610",
            12288,
            Board::Latched,
        ),
        (
            "7369a2d3fb81ddc4c8086bbcd245c11ea7aaa331",
            16384,
            Board::Latched,
        ),
    ] {
        let facts = catalogue.odyssey2_by_sha1(&hash(key));
        assert_eq!(facts.board.unwrap().value, Cartridge::Board(board));
        assert_eq!(facts.size.unwrap().value, size);
        assert!(board.accepts(size));
    }
}

#[test]
fn odyssey2_voice_and_chess_keep_companion_chips_separate() {
    let catalogue = reviewed();
    let lookup = |key| catalogue.odyssey2_by_sha1(&hash(key));
    let chess = lookup(CHESS_CONSOLE_ROM_SHA1);
    assert_eq!(chess.board.unwrap().value, Cartridge::Module(Module::Chess));
    assert_eq!(chess.size.unwrap().value, CHESS_CONSOLE_ROM_LEN);
    assert_eq!(lookup(CHESS_ROM_SHA1), Odyssey2Facts::default());
    let sid = lookup("dfed128d213d4192313f85fe2b8716579c2fc995");
    assert!(sid.voice.unwrap().value);
    let speech = sid.speech_rom.unwrap().value;
    assert_eq!(speech.len, CARTRIDGE_SPEECH_LEN);
    assert_eq!(lookup(speech.sha1), Odyssey2Facts::default());
    let usa = lookup("ee456305397ecbd54fffa0bb7a894f53976d2a7c");
    assert!(usa.voice.unwrap().value);
    assert_eq!(usa.speech_rom, None);
    // The other Turtles program has no documented Voice support.
    let europe = lookup("1fdca749675f62212d0b79c5f0911bcabc4e4e11");
    assert_eq!(europe.voice, None);
    assert!(europe.pin_b.unwrap().value);
    assert_eq!(europe.plus, None);
}

#[test]
fn odyssey2_g7400_and_jopac_distinguish_enhancements_from_requirements() {
    use Odyssey2Region::{Europe, France};
    use VideopacPlus::{Enhanced, Required};
    let catalogue = reviewed();
    for (key, market, serial, plus) in [
        (
            "9253586337917bda0b7c43dbb251999b6c974f30",
            Europe,
            "52+",
            Enhanced,
        ),
        (
            "8e8fe23225631eef673517f3e2970eade15b7a5c",
            Europe,
            "56+",
            Required,
        ),
        (
            "004ea921b691db6b310f5b51c495df9b86be3aa8",
            France,
            "JXA D03",
            Enhanced,
        ),
        (
            "f6de2f95e5cf4849a4d7071b1a470c3ef0634e5f",
            France,
            "JXT E05",
            Required,
        ),
    ] {
        let facts = catalogue.odyssey2_by_sha1(&hash(key));
        let release = &facts.releases.unwrap().value[0];
        assert_eq!(release.region, market);
        assert_eq!(release.region.video_standard(), VideoStandard::Pal);
        assert_eq!(release.serial.as_deref(), Some(serial));
        assert_eq!(facts.plus.unwrap().value, plus);
        assert!(facts.pin_b.unwrap().value);
        assert!(facts.voice.is_none());
    }
}

#[test]
fn odyssey2_omissions_inherit_but_user_corrections_win_per_field() {
    let key = "e9a8996c4fb87120d8620ab8876b90ddb48335db";
    let mut catalogue = Catalogue {
        reviewed: load(&row(
            key,
            r#"board = "standard", voice = true, pin_b = true"#,
        ))
        .unwrap(),
        user: load(&row(key, "voice = false")).unwrap(),
    };
    let facts = catalogue.odyssey2_by_sha1(&hash(key));
    assert_eq!(
        facts.board.unwrap().value,
        Cartridge::Board(Board::DataReadable)
    );
    assert!(matches!(facts.board.unwrap().origin, Origin::Pcb(_)));
    assert!(!facts.voice.unwrap().value);
    assert!(matches!(facts.voice.unwrap().origin, Origin::User { .. }));
    assert!(matches!(
        facts.pin_b.unwrap().origin,
        Origin::Reviewed {
            confidence: Confidence::SingleSource,
            ..
        }
    ));
    catalogue.user = load(&row(key, r#"board = "standard""#)).unwrap();
    let corrected = catalogue.odyssey2_by_sha1(&hash(key));
    assert_eq!(
        corrected.board.unwrap().value,
        Cartridge::Board(Board::Standard)
    );
    assert!(corrected.voice.unwrap().value);
}

#[test]
fn odyssey2_invalid_or_duplicate_rows_reject_the_file() {
    let key = "ab".repeat(20);
    let good = row(&key, "voice = true");
    for invalid in [
        row(&key.to_uppercase(), "voice = false"),
        row("abcd", "voice = true"),
        row(&"gg".repeat(20), "voice = true"),
        row(&"cd".repeat(20), ""),
        row(&"cd".repeat(20), r#"title = "not hardware""#),
        row(&"cd".repeat(20), r#"board = "guess""#),
        row(&"cd".repeat(20), r#"board = "standard", size = 12288"#),
        row(&"cd".repeat(20), r#"board = "c7010", size = 8192"#),
        row(&"cd".repeat(20), r#"plus = "maybe""#),
        row(&"cd".repeat(20), r#"releases = [{ region = "mars" }]"#),
        row(
            &"cd".repeat(20),
            r#"releases = [{ region = "usa", serial = " " }]"#,
        ),
        row(
            &"cd".repeat(20),
            r#"releases = [{ region = "usa" }, { region = "usa" }]"#,
        ),
    ] {
        assert!(load(&format!("{good}{invalid}")).is_err(), "{invalid}");
    }
}

#[test]
fn odyssey2_program_lookup_is_exact_and_unknowns_keep_the_length_rule() {
    let mut image = vec![0; 4096];
    let key = format!("{:X}", Sha1::digest(&image));
    let catalogue = Catalogue {
        reviewed: load(&row(&key, r#"board = "data-readable""#)).unwrap(),
        ..Catalogue::default()
    };
    let facts = catalogue.odyssey2(&image);
    assert_eq!(
        facts.board.unwrap().value,
        Cartridge::Board(Board::DataReadable)
    );
    assert_eq!(facts, catalogue.odyssey2_by_sha1(&hash(&key)));
    image[4095] = 1;
    assert_eq!(catalogue.odyssey2(&image), Odyssey2Facts::default());
    for size in [2048, 2049, 3072, 4096, 6144, 8192, 12288, 16384] {
        let dump = vec![0; size];
        assert_eq!(odyssey2::lookup(&dump), Odyssey2Facts::default());
        assert_eq!(odyssey2::identify(&dump), None);
    }
}
