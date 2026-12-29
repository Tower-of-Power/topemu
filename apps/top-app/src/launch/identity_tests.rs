// SPDX-License-Identifier: MPL-2.0
//! The settings key and the state file of every kind of title (ADR-0066 §2.5).
//!
//! These names are on players' disks. A change here loses settings and states,
//! so an expected value in this file is never edited: a new form gets a new row.
//! Names that need stock firmware are pinned beside the code that builds them
//! (`ngcd`, `tdo`, `pcfx`, `mld`), and the folder of a cartridge with a disc in
//! `desktop::disc`.
#![allow(clippy::result_large_err)] // Cold launch-error path.

use super::{
    no_disc_tests::{stand_in, x32cd_bios},
    *,
};
use crate::{disc_target::tests::cue, folders::Folders, load_error::tests::synthetic_cartridge};
use top_content::DiscFamily;
use top_ui::settings::DataFolder;

pub(super) struct Player {
    dir: tempfile::TempDir,
    pub(super) folders: Folders,
    pub(super) config: Config,
}

impl Player {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::load(dir.path().join("data"), dir.path().join("legacy")).unwrap();
        let config = folders.start().unwrap().0.settings.clone();
        Self {
            dir,
            folders,
            config,
        }
    }

    pub(super) fn file(&self, name: &str, bytes: &[u8]) -> Source {
        let path = self.dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        Source::file(path)
    }

    pub(super) fn stage(&self, source: &Source) -> Result<Staged, Refusal> {
        stage_game(&self.config, &self.folders, source, None)
    }

    /// The first state file, from the folder of states.
    fn slot(&self, files: &crate::folders::GameFiles) -> String {
        let states = self.folders.path(DataFolder::States, &self.config);
        let slot = files.slots[0].strip_prefix(states).unwrap();
        slot.to_str().unwrap().replace('\\', "/")
    }

    /// The key a start of `disc` as `family` uses, whether it starts or lacks
    /// firmware.
    fn disc_key(&self, disc: &Source, family: DiscFamily) -> String {
        let candidate = ngcd::Candidate {
            path: disc.path.clone(),
            probe: ngcd::inspect(
                &disc.path,
                &top_content::ImportOptions::new(),
                &ngcd::stream_options(&self.folders, &self.config),
            )
            .unwrap(),
        };
        let trace = crate::load_trace::Trace::default();
        key(stage_selected_disc(
            &self.config,
            &self.folders,
            disc,
            Some(candidate),
            family,
            &trace,
        ))
    }
}

fn key(result: Result<Staged, Refusal>) -> String {
    match result {
        Ok(staged) => staged.key,
        Err(refusal) => {
            let Refusal { key, problem, .. } = refusal;
            key.unwrap_or_else(|| panic!("{}: {}", problem.summary, problem.detail))
        }
    }
}

fn hex(text: &str, prefix: &str, digits: usize) -> bool {
    text.strip_prefix(prefix).is_some_and(|rest| {
        rest.len() == digits
            && rest
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

/// `region` is the high digit of the last header byte: 4 is Master System, 6 is
/// Game Gear.
pub(crate) fn sega_8bit(region: u8) -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0] = 0x76;
    rom[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
    rom[0x7fff] = region << 4 | 0x0c;
    rom
}

pub(crate) fn game_boy(colour: u8) -> Vec<u8> {
    const LOGO: [u8; 48] = [
        0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c, 0x00,
        0x0d, 0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6, 0xdd, 0xdd,
        0xd9, 0x99, 0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc, 0x99, 0x9f, 0xbb,
        0xb9, 0x33, 0x3e,
    ];
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x102].copy_from_slice(&[0x18, 0xfe]);
    rom[0x104..0x134].copy_from_slice(&LOGO);
    rom[0x143] = colour;
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0, |sum: u8, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    rom
}

pub(crate) fn snes() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[..2].copy_from_slice(&[0x78, 0xdb]);
    rom[0x7fc0..0x7fd5].copy_from_slice(b"TOPEMU IDENTITY TEST ");
    rom[0x7fd5] = 0x20;
    rom[0x7fd7] = 0x05;
    rom[0x7fd9] = 1;
    rom[0x7fdc..0x7fe0].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
    rom[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
    rom
}

pub(crate) fn nes() -> Vec<u8> {
    let mut rom = vec![0xea; 16 + 0x4000 + 0x2000];
    rom[..16].copy_from_slice(b"NES\x1a\x01\x01\x00\x08\0\0\0\0\0\0\0\0");
    rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
    rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&[0x00, 0xc0]);
    rom
}

pub(crate) fn neo_geo_pocket() -> Vec<u8> {
    let mut rom = vec![0; 0x8_0000];
    rom[..28].copy_from_slice(b"COPYRIGHT BY SNK CORPORATION");
    rom[0x1c..0x20].copy_from_slice(&0x20_0040_u32.to_le_bytes());
    rom
}

pub(crate) fn lynx() -> Vec<u8> {
    // A BS93 program at $0200, which needs no boot ROM.
    let mut program = b"\x80\x08\x02\x00\x00\x0cBS93".to_vec();
    program.extend([0x80, 0xfe]);
    program
}

pub(crate) fn atari_7800() -> Vec<u8> {
    let mut rom = vec![0; 128 + 0x8000];
    rom[0] = 1;
    rom[1..10].copy_from_slice(b"ATARI7800");
    rom[49..53].copy_from_slice(&0x8000_u32.to_be_bytes());
    rom[100..128].copy_from_slice(b"ACTUAL CART DATA STARTS HERE");
    rom[128..].fill(0xea);
    let end = rom.len();
    rom[end - 4..].copy_from_slice(&[0x00, 0x80, 0x00, 0x80]);
    rom
}

/// A cartridge or disk image has the SHA-256 of its file for a key, with no
/// prefix, whatever the system.
#[test]
fn an_image_is_named_by_its_bytes() {
    assert_eq!(
        game_key(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn a_cartridge_keeps_its_key_and_its_state_file() {
    let mut player = Player::new();
    player
        .config
        .options
        .insert(top_session::NGP_HLE_BIOS_KEY.into(), "on".into());
    let mut wrong = Vec::new();
    // `@` is the key.
    for (name, bytes, slot) in [
        ("one.md", synthetic_cartridge(), "one.slot1.state"),
        ("two.sms", sega_8bit(4), "sms-@.slot1.state"),
        ("three.gg", sega_8bit(6), "gg-@.slot1.state"),
        ("four.sg", vec![0; 0x8000], "sg-@.slot1.state"),
        ("five.sc", vec![0; 0x8000], "sc-@.slot1.state"),
        ("six.a26", vec![0xea; 0x1000], "a26-@.slot1.state"),
        ("eight.gb", game_boy(0), "gb-@.slot1.state"),
        ("nine.gbc", game_boy(0xc0), "gb-@.slot1.state"),
        ("ten.gba", vec![0; 0x400], "gba-@.slot1.state"),
        ("eleven.nes", nes(), "nes-@.slot1.state"),
        ("twelve.sfc", snes(), "snes-@.slot1.state"),
        ("thirteen.pce", vec![0xea; 0x8000], "pce-@.slot1.state"),
        ("fourteen.sgx", vec![0xea; 0x8000], "pce-@.slot1.state"),
        ("fifteen.ngp", neo_geo_pocket(), "ngp-@.slot1.state"),
        ("sixteen.ngc", neo_geo_pocket(), "ngp-@.slot1.state"),
        ("seventeen.o", lynx(), "lynx-@.slot1.state"),
        ("eighteen.vb", vec![0; 0x400], "vb-@.slot1.state"),
        ("xegs.car", xegs_cartridge(), "a8-@.slot1.state"),
    ] {
        let source = player.file(name, &bytes);
        let key = game_key(&bytes);
        match player.stage(&source) {
            Ok(staged) => {
                let found = (staged.key.clone(), player.slot(&staged.files));
                if found != (key.clone(), slot.replace('@', &key)) {
                    wrong.push(format!("{name}: {found:?}"));
                }
            }
            Err(Refusal { problem, .. }) => {
                wrong.push(format!("{name}: {}: {}", problem.summary, problem.detail));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A 32 KiB XEGS cartridge, named so by its header.
fn xegs_cartridge() -> Vec<u8> {
    let mut bytes = b"CART\0\0\0\x0c\0\0\0\0\0\0\0\0".to_vec();
    bytes.resize(16 + 0x8000, 0xea);
    let sum: u32 = bytes[16..].iter().map(|byte| u32::from(*byte)).sum();
    bytes[8..12].copy_from_slice(&sum.to_be_bytes());
    bytes
}

/// These need stock firmware to start. The refusal carries the key, and the
/// start takes its files from the function called here.
#[test]
fn a_cartridge_without_its_firmware_keeps_its_key_and_its_state_file() {
    type Files = fn(&Folders, &Config, &str) -> crate::folders::GameFiles;
    let player = Player::new();
    let rows: [(&str, Vec<u8>, Files, &str); 6] = [
        (
            "one.a52",
            vec![0xea; 0x4000],
            a5200::save_files,
            "a5200-@.slot1.state",
        ),
        (
            "five.int",
            vec![0; 0x2000],
            |folders, config, key| own_save_files(folders, config, Family::Intellivision, key),
            "intv-@.slot1.state",
        ),
        (
            "six.chf",
            vec![0; 0x800],
            channelf::save_files,
            "channelf-@.slot1.state",
        ),
        (
            "four.a78",
            atari_7800(),
            a7800::save_files,
            "a7800-@.slot1.state",
        ),
        (
            "two.tgc",
            vec![0xea; 0x8000],
            |folders, config, key| own_save_files(folders, config, Family::Gamecom, key),
            "gamecom-@.slot1.state",
        ),
        (
            "three.o2",
            vec![0xea; 0x800],
            |folders, config, key| own_save_files(folders, config, Family::Odyssey2, key),
            "odyssey2-@.slot1.state",
        ),
    ];
    for (name, bytes, files, slot) in rows {
        let refusal = player.stage(&player.file(name, &bytes)).err();
        let found = refusal.unwrap_or_else(|| panic!("{name} started")).key;
        let key = game_key(&bytes);
        assert_eq!(found.as_deref(), Some(key.as_str()), "{name}");
        assert_eq!(
            player.slot(&files(&player.folders, &player.config, &key)),
            slot.replace('@', &key),
            "{name}"
        );
    }
    let key = game_key(b"disk");
    let files = nes::fds_save_files(&player.folders, &player.config, &key);
    assert_eq!(player.slot(&files), format!("fds-{key}.slot1.state"));
}

/// Legacy Play preferences resolve to the original Exact files.
#[test]
fn a_jaguar_cartridge_keeps_its_state_files() {
    let mut player = Player::new();
    let key = game_key(b"cartridge");
    let named = player
        .folders
        .game(&player.config, &key, Some("one"))
        .unwrap();
    // The library names a file by title once it exists.
    fs::create_dir_all(named.slots[0].parent().unwrap()).unwrap();
    fs::write(&named.slots[0], b"state").unwrap();
    for (profile, slot) in [
        ("exact", "one.slot1.state".to_owned()),
        ("play", "one.slot1.state".to_owned()),
    ] {
        player.config.options.insert(
            top_session::jag::EXECUTION_PROFILE_KEY.into(),
            profile.into(),
        );
        let files = jag::library_save_files(&player.folders, &player.config, &key).unwrap();
        assert_eq!(player.slot(&files), slot, "{profile}");
    }
}

#[test]
fn a_channel_f_start_with_an_empty_slot_keeps_its_state_files() {
    let player = Player::new();
    let key = top_runtime::content_key::CHANNELF_EMPTY;
    let files = channelf::save_files(&player.folders, &player.config, key);
    assert_eq!(player.slot(&files), "channelf-empty.slot1.state");
}

/// A start with no cartridge keeps its original state file stem.
#[test]
fn an_xegs_console_start_keeps_its_state_files() {
    let player = Player::new();
    let slots = ["a8-empty.slot1.state", "a8-basic.slot1.state"];
    let entries = a8::entries();
    assert_eq!(entries.len(), slots.len());
    for (entry, slot) in entries.iter().zip(slots) {
        let files = a8::save_files(&player.folders, &player.config, &entry.key);
        assert_eq!(player.slot(&files), slot);
    }
}

#[test]
fn a_neo_geo_set_and_a_cabinet_keep_their_names() {
    let player = Player::new();
    let mut image = vec![0; 0x1000];
    image[..4].copy_from_slice(b"NEO\x01");
    let source = player.file("someset.neo", &image);
    // The name of the set is the key, not its bytes.
    let set = neogeo_key(&source).unwrap();
    assert_eq!(set, "neogeo-someset");
    assert_eq!(neogeo::state_stem(&set), "neogeo-neogeo-someset");

    let cabinet = neogeo::SavedCabinet {
        id: *b"\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f",
        name: "Cabinet".into(),
        variant: "mv-2".into(),
        slots: vec![Some(source.path.display().to_string()), None],
    };
    let cabinet = key(neogeo::stage_cabinet(
        &player.config,
        &player.folders,
        &cabinet,
    ));
    assert_eq!(cabinet, "cabinet-000102030405060708090a0b0c0d0e0f");
    assert_eq!(
        neogeo::state_stem(&cabinet),
        "neogeo-cabinet-000102030405060708090a0b0c0d0e0f"
    );
}

/// The digits are the fingerprint of one fixed image. They also hold the
/// canonical form of a disc in place.
#[test]
fn a_disc_keeps_the_key_of_each_system() {
    const DISC: &str = "5f8766795671f6bf5b3d671eb948d2030c52c7400ad9ba54bf55ab9a2483045f";
    let player = Player::new();
    let (disc, _) = cue(player.dir.path(), "disc", false);
    let disc = Source::file(disc);
    for (family, prefix) in [
        (DiscFamily::NeoGeoCd, "ngcd-disc-"),
        (DiscFamily::Tdo, "tdo-disc-"),
        (DiscFamily::PcFx, "pcfx-disc-"),
        (DiscFamily::PlayStation, "psx-disc-"),
        (DiscFamily::Dreamcast, "dc-disc-"),
        (DiscFamily::Saturn, "saturn-disc-"),
    ] {
        assert_eq!(
            player.disc_key(&disc, family),
            format!("{prefix}{DISC}"),
            "{family:?}"
        );
    }
    let probed = ngcd::probe(
        &disc.path,
        &top_content::ImportOptions::new(),
        &ngcd::stream_options(&player.folders, &player.config),
    )
    .unwrap();
    assert_eq!(jag::disc_key(&probed.disc), format!("jag-disc-{DISC}"));
    let pce = format!("pcecd-{}", "ab".repeat(20));
    assert_eq!(pcecd::key_of([0xab; 20]), pce);
    // A LaserDisc package takes its files from the same function.
    let files = pce::save_files(&player.folders, &player.config, &pce);
    assert_eq!(player.slot(&files), format!("pce-{pce}.slot1.state"));
}

#[test]
fn a_program_and_a_laserdisc_package_keep_their_keys() {
    let player = Player::new();
    let program = player.file("one.ex", b"program");
    assert_eq!(
        pcfx::huexe_key(&program.path).unwrap(),
        "pcfx-exe-1310ca2c8932dbd118668bd97442558a3e1f546b5e15c69699dfbd6024f548d8"
    );
    let spec = top_mmi_synth::MmiSpec::ldrom2();
    let path = player.dir.path().join("two.mmi");
    top_mmi_synth::write_mmi_to_path(&path, &spec).unwrap();
    let digest = top_content::mmi::MediaInfo::probe(&path)
        .unwrap()
        .manifest_sha256;
    assert_eq!(
        pceld::key_at(&path).unwrap(),
        format!("pceld-{}", crate::diagnostic_log::hex(&digest))
    );
}

#[test]
fn a_console_with_nothing_in_it_keeps_its_word() {
    let mut player = Player::new();
    let trace = crate::load_trace::Trace::default();
    let source = Source::file("console");
    let (config, folders) = (&player.config, &player.folders);
    assert_eq!(
        key(tdo::stage(config, folders, &source, None, &trace)),
        "tdo-empty"
    );
    assert_eq!(
        key(pcfx::stage(config, folders, &source, None, &trace)),
        "pcfx-empty"
    );
    assert_eq!(
        key(ngcd::stage(config, folders, &source, None, &trace)),
        "ngcd-player"
    );
    assert_eq!(
        key(mld::stage(
            config,
            folders,
            &source,
            Some(top_session::CdRegion::Japan),
            &trace
        )),
        "mega-ld-player-japan"
    );
    let bios = player.file("bios", &stand_in());
    crate::bios::set_path(
        &mut player.config,
        top_runtime::firmware::Slot::CdUsa.key(),
        bios.path.to_str(),
    );
    let staged = stage_no_disc(&player.config, &player.folders, None, None).unwrap();
    assert_eq!(staged.key, "mega-cd-usa");
    assert_eq!(player.slot(&staged.files), "mega-cd-usa-nodisc.slot1.state");
}

/// The key of a Mega CD game follows the machine, whose fingerprint changes
/// with the core. Only its form is fixed; the second key is the lasting one.
#[test]
fn a_sega_disc_set_keeps_its_keys_and_its_state_files() {
    let mut player = Player::new();
    x32cd_bios(&mut player.config, player.dir.path());
    let (plain, _) = cue(player.dir.path(), "plain", false);
    let staged = player.stage(&Source::file(plain)).unwrap();
    assert!(hex(&staged.key, "mega-cd-", 32), "{}", staged.key);
    assert_eq!(
        staged.machine_key.as_deref(),
        Some("mega-cd-disc-4a4ba1ef649266563c1db9a092a8ec0d766bbf6b9e648624aff0a9293c06487c")
    );
    assert_eq!(
        player.slot(&staged.files),
        format!("{}.slot1.state", staged.key)
    );

    let (enhanced, _) = cue(player.dir.path(), "enhanced", true);
    let staged = player.stage(&Source::file(enhanced)).unwrap();
    assert_eq!(
        staged.key,
        "32x-cd-f98aae06c369a8fef4d34bdb140997701d1e80d278fd79d54b9f5c46255ff52e"
    );
    assert_eq!(
        player.slot(&staged.files),
        "exact/32x-cd-f98aae06c369a8fef4d34bdb140997701d1e80d278fd79d54b9f5c46255ff52e.slot1.state"
    );
}

#[test]
fn a_hosted_core_keeps_its_state_files() {
    let player = Player::new();
    let key = game_key(b"game");
    let files = |key: &str, has_rom| {
        let (folders, config) = (&player.folders, &player.config);
        player.slot(&libretro::hosted_files(
            folders, config, "core", key, has_rom,
        ))
    };
    assert_eq!(
        files(&key, true),
        format!("libretro-core-{key}.slot1.state")
    );
    assert_eq!(
        files("libretro-nogame-core", false),
        "libretro-nogame-core.slot1.state"
    );
}

#[test]
fn no_launcher_builds_a_staged_game_with_another_consoles_family() {
    let expected: &[(&str, &[&str])] = &[
        ("a2600.rs", &["Atari2600"]),
        ("a5200.rs", &["Atari5200"]),
        // Atari 2600 cartridges started on Atari 7800 hardware keep their content family.
        ("a7800.rs", &["Atari2600"]),
        ("a8.rs", &["Atari8Bit"]),
        ("channelf.rs", &["Channelf"]),
        ("coleco.rs", &["Coleco"]),
        ("dc.rs", &["Dc"]),
        ("gb.rs", &["GameBoy", "GameBoyColor"]),
        ("gba.rs", &["GameBoyAdvance"]),
        ("intv.rs", &["Intellivision"]),
        ("jag.rs", &["Jaguar"]),
        // Hosted third-party cores dispatch through `Launch::Libretro`.
        ("libretro.rs", &["MegaDrive"]),
        ("lynx.rs", &["Lynx"]),
        // Mega LD is a Mega Drive disc system.
        ("mld.rs", &["MegaDrive"]),
        ("n64.rs", &["N64"]),
        ("neogeo.rs", &["NeoGeo"]),
        ("nes.rs", &["Nes", "Fds"]),
        ("ngcd.rs", &["NeoGeoCd"]),
        ("odyssey.rs", &["Odyssey"]),
        // LaserActive NEC PAC is a PC Engine disc system.
        ("pceld.rs", &["PcEngine"]),
        ("pcfx.rs", &["Pcfx"]),
        ("psx.rs", &["Psx"]),
        ("snes.rs", &["Snes"]),
        ("tdo.rs", &["Tdo"]),
        ("vb.rs", &["VirtualBoy"]),
    ];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/launch");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if name.ends_with("_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let families: Vec<String> = text
            .lines()
            .filter_map(|line| {
                let value = line.trim().strip_prefix("family:")?.trim();
                let (_, rest) = value.split_once("Family::")?;
                let variant = rest
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect::<String>();
                (!variant.is_empty()).then_some(variant)
            })
            .collect();
        if !families.is_empty() {
            found.push((name, families));
        }
    }
    found.sort();
    let mut wrong = Vec::new();
    for (file, variants) in &found {
        let Some((_, allowed)) = expected.iter().find(|(name, _)| *name == file) else {
            wrong.push(format!("{file}: unlisted launcher sets {variants:?}"));
            continue;
        };
        for variant in variants {
            if !allowed.contains(&variant.as_str()) {
                wrong.push(format!(
                    "{file}: found Family::{variant}, expected {allowed:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(found.iter().any(|(name, _)| name == "pcfx.rs"));
    assert!(found.iter().any(|(name, _)| name == "tdo.rs"));
}

#[test]
fn preload_preserves_mega_cd_keys_slots_and_mounted_sectors() {
    let mut player = Player::new();
    x32cd_bios(&mut player.config, player.dir.path());
    let (path, bin) = cue(player.dir.path(), "preload", false);
    let source = Source::file(path);
    let streamed = player.stage(&source).unwrap();
    player.config.preload_game_in_ram = true;
    let loaded = player.stage(&source).unwrap();
    assert_eq!(loaded.key, streamed.key);
    assert_eq!(loaded.machine_key, streamed.machine_key);
    assert_eq!(loaded.files.slots, streamed.files.slots);
    assert_eq!(loaded.content, streamed.content);
    let expected = fs::read(&bin).unwrap();
    fs::remove_file(bin).unwrap();
    let toc = &loaded.sega_cd().unwrap().diagnostic_discs()[0];
    let mut frame = top_core::Frame::default();
    toc.read_frame(150, &mut frame).unwrap();
    assert_eq!(frame.raw.as_slice(), expected);
}

#[test]
fn sega_disc_boot_omits_the_empty_cartridge_and_firmware() {
    use top_runtime::RuntimeSession;

    let mut player = Player::new();
    x32cd_bios(&mut player.config, player.dir.path());
    let empty = stage_no_disc(&player.config, &player.folders, None, None).unwrap();
    let session = empty.no_disc().unwrap().session(None).unwrap();
    let id = session.content_id().unwrap();
    assert_eq!(id.profile.key(), "sega.mcd");
    assert!(id.media.is_empty());

    for (profile, enhanced) in [("sega.mcd", false), ("sega.32xcd", true)] {
        let (path, _) = cue(player.dir.path(), profile, enhanced);
        let staged = player.stage(&Source::file(path)).unwrap();
        let disc = &staged.sega_cd().unwrap().diagnostic_discs()[0];
        let id = match &staged.launch {
            Launch::MegaCd(cd) => cd.session(None).unwrap().content_id(),
            Launch::X32Cd(cd) => cd.media.session(None).unwrap().content_id(),
            _ => panic!("expected a Sega disc boot"),
        }
        .unwrap();
        assert_eq!(id.profile.key(), profile);
        assert_eq!(id.media.len(), 1);
        assert_eq!(id.disc(0).unwrap().digest, disc.fingerprint().unwrap());
    }
}
