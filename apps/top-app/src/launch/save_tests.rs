// SPDX-License-Identifier: MPL-2.0
//! The save file that a start of each family uses (ADR-0070 §3.2).
//!
//! These files are on players' disks. A changed name leaves the save behind, so
//! an expected value in this file is never edited: a new form gets a new row.
//! `an_image_is_named_by_its_bytes` in `identity_tests` pins the key itself.
//! The names that `top-runtime` builds alone, and the formats, are pinned in
//! `crates/top-runtime/tests/save_files.rs`.

use super::{
    identity_tests::{Player, game_boy, nes, sega_8bit, snes},
    *,
};
use top_ui::settings::DataFolder;

/// The save file of a start, from the folder of saves.
fn save(player: &Player, name: &str, bytes: &[u8]) -> String {
    match player.stage(&player.file(name, bytes)) {
        Ok(staged) => in_saves(player, &staged.files.save),
        Err(Refusal { problem, .. }) => {
            panic!("{name}: {}: {}", problem.summary, problem.detail)
        }
    }
}

fn in_saves(player: &Player, path: &std::path::Path) -> String {
    let saves = player.folders.path(DataFolder::Saves, &player.config);
    let file = path.strip_prefix(saves).unwrap();
    file.to_str().unwrap().replace('\\', "/")
}

#[test]
fn a_master_system_cartridge_keeps_its_save_file() {
    let mut player = Player::new();
    let rom = sega_8bit(4);
    let key = game_key(&rom);
    player
        .config
        .game_boards
        .insert(key.clone(), "sms-codemasters-sram".into());
    assert_eq!(
        save(&player, "one.sms", &rom),
        format!("sms-{key}-codemasters-8k.srm")
    );
}

#[test]
fn a_game_boy_cartridge_keeps_its_save_file() {
    let mut rom = game_boy(0);
    // MBC1 with 8 KiB of battery RAM.
    rom[0x147] = 0x03;
    rom[0x149] = 0x02;
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0, |sum: u8, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    let key = game_key(&rom);
    assert_eq!(
        save(&Player::new(), "one.gb", &rom),
        format!("{key}-02-02-2000.sav")
    );
}

#[test]
fn a_game_boy_advance_cartridge_keeps_its_save_file() {
    let mut rom = vec![0; 0x400];
    rom[0x200..0x209].copy_from_slice(b"SRAM_V113");
    let key = game_key(&rom);
    assert_eq!(
        save(&Player::new(), "one.gba", &rom),
        format!("gba-{key}-s0-sram32k.sav")
    );
}

#[test]
fn a_super_nintendo_cartridge_keeps_its_save_file() {
    let mut rom = snes();
    // ROM with 8 KiB of battery RAM.
    rom[0x7fd6] = 2;
    rom[0x7fd8] = 3;
    let key = game_key(&rom);
    assert_eq!(
        save(&Player::new(), "one.sfc", &rom),
        format!("snes-{key}-m2-8192b.srm")
    );
}

#[test]
fn a_nintendo_cartridge_keeps_its_save_file() {
    let mut rom = nes();
    // Mapper 1 with 8 KiB of battery RAM.
    rom[6] = 0x12;
    rom[10] = 0x70;
    // The name has the digest of the contents, without the 16-byte header.
    let key = game_key(&rom[16..]);
    assert_eq!(
        save(&Player::new(), "one.nes", &rom),
        format!("nes-{key}-1.0-6000-2000-8192.sav")
    );
}

/// The writes to a disk, under the key of its image.
#[test]
fn a_famicom_disk_keeps_its_save_file() {
    let player = Player::new();
    let key = game_key(b"disk");
    let files = nes::fds_save_files(&player.folders, &player.config, &key);
    assert_eq!(in_saves(&player, &files.save), format!("fds-{key}.fdsd"));
}

/// One memory unit for every game.
#[test]
fn the_memory_unit_of_the_atari_2600_keeps_its_file() {
    assert_eq!(
        save(&Player::new(), "one.a26", &[0xea; 0x1000]),
        "atari-2600-savekey.eeprom"
    );
}

/// A start from the command line has the video standard in its names. It needs a
/// boot ROM, so those names are not pinned here.
#[test]
fn a_jaguar_cd_keeps_its_three_save_files() {
    let player = Player::new();
    let paths = jag::cd_save_paths(&player.config, &player.folders, "game");
    assert_eq!(
        paths.map(|path| in_saves(&player, &path)),
        [
            "jag-memory-track-cart-eeprom.srm",
            "jag-cd-butch2-eeprom.srm",
            "jag-cd-butch2-memory-track-at29c010.srm",
        ]
    );
}

#[test]
fn a_neo_geo_keeps_its_store_and_its_list_of_cabinets() {
    let player = Player::new();
    let saves = player.folders.path(DataFolder::Saves, &player.config);
    let store = neogeo::store_dir(&saves);
    assert_eq!(in_saves(&player, &store), "neogeo");

    // A list written by hand reads back: the names are the file's format.
    fs::create_dir_all(&store).unwrap();
    fs::write(
        store.join("cabinets.toml"),
        "[[cabinets]]\n\
         id = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]\n\
         name = \"Cabinet\"\n\
         variant = \"mv-2\"\n\
         slots = [\"one.neo\", \"\"]\n",
    )
    .unwrap();
    let cabinet = neogeo::SavedCabinet {
        id: std::array::from_fn(|i| u8::try_from(i).unwrap()),
        name: "Cabinet".into(),
        variant: "mv-2".into(),
        slots: vec![Some("one.neo".into()), None],
    };
    assert_eq!(neogeo::load_cabinets(&store), [cabinet]);
}

/// The names stand in `crates/top-runtime/tests/save_files.rs`; here is which of
/// them a card uses, and in which order.
#[test]
fn a_pc_engine_card_keeps_the_files_of_its_units() {
    let mut player = Player::new();
    for key in [pce::PCE_TENNOKOE2_KEY, pce::PCE_MEMORY_BASE_KEY] {
        player.config.options.insert(key.into(), "on".into());
    }
    let source = player.file("one.pce", &vec![0xea; 0x8000]);
    let Ok(staged) = player.stage(&source) else {
        panic!("a card starts without firmware");
    };
    let (folder, names) = staged.pce_saves().unwrap();
    assert_eq!(
        folder,
        player.folders.path(DataFolder::Saves, &player.config)
    );
    assert_eq!(
        names.each_ref().map(Option::as_deref),
        [
            Some("pce-bram-pce-tennokoe2-jp.srm"),
            None,
            Some("pce-memory-base-128.srm"),
        ]
    );
}
