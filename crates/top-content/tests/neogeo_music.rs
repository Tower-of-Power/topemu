// SPDX-License-Identifier: MPL-2.0
//! Acceptance tests for the Neo Geo cartridge `.neo` music export target (#966).
//!
//! Verifies that a synthetic `TopSound` Neo Geo cartridge song exports through
//! `top_content::neogeo::export_music_neo` (reusing `Exporter` and
//! `NeoFile::encode`), is accepted by `Importer::import_neo` against both an
//! empty catalogue and the built-in recipe catalogue, round-trips through
//! `Exporter::export` byte for byte, and produces stable, pinned region hashes
//! and manifest identity.

use top_content::neogeo::{
    Catalogue, Exporter, Importer, NeoFile, NeoMetadata, UNIDENTIFIED_RECIPE,
    export_music_cartridge, export_music_neo, recipe,
};
use top_music::{Id, Row, Song, compiler, format, rom};

/// Minimal deterministic two-row synthetic song exercising SSG, ADPCM-A (V-A)
/// and ADPCM-B (V-B) so every region hash and the prepared manifest digest are
/// pinned.
const PINNED_SONG_TOML: &str = r#"
version = 7
engine = 1
render_profile = "neogeo-mvs-v1"
target = "neogeo"

[instruments.01]
kind = "psg"
volume = 12
[instruments.02]
kind = "adpcm-a"
sample = "00"
root_note = 48
[instruments.03]
kind = "adpcm-b"
sample = "01"
root_note = 48

[samples.00]
codec = "u8"
rate = 8000
data = "CzBVep/E6Q4zWH2ix+wRNluApcrvFDleg6jN8hc8YYar0PUaP2SJrtP4HUJnjLHW+yBFao+02f4jSG2St9wBJktwlbrfBClOc5i94gcsUXabwOUKL1R5nsPoDTJXfKHG6xA1Wn+kye4TOF2Cp8zxFjtgharP9Bk+Y4it0vccQWY="
sha256 = "0aedd4856f8eba0963627336ad5144a9a7dbe12498e6066f0165fc97d8ddee4c"
[samples.01]
codec = "u8"
rate = 6944
data = "QEhQWGBocHiAiJCYoKiwuMC4sKigmJCIgHhwaGBYUEhASFBYYGhweICIkJigqLC4wLiwqKCYkIiAeHBoYFhQSA=="
sha256 = "b398becc0fd4360777505d39424f95ca40889972ba2dc1df970acd37474fa800"

[[subsongs]]
speed = 1
orders = [["00","00","00","00","00","00","00","00","00","00","00","00","00","00"]]
patterns = [
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["C-4 01 0F 2000", "OFF .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["C-3 02 1F 2103", "OFF .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["C-4 03 FF 2103", "OFF .. .. ..."] },
]

[ext.metadata]
title = "SYNTH NEOGEO"
author = "TOPSOUND"
"#;

fn pinned_synthetic_song() -> Song {
    format::read_song(PINNED_SONG_TOML).unwrap()
}

/// Pinned canonical manifest of [`pinned_synthetic_song`]: locks every region
/// length, every region SHA-256, and the overall prepared manifest identity.
const PINNED_MANIFEST: &str = "\
topemu-neogeo-prepared 1
recipe neo.import.v1
cart-ram 0
P 131072 a79116a0eff97755ac3adfecb9730bea90290426fd6a7cfeb2d412db78fb0ce1
S 32768 5fdd1b634761e01ddcf2f254d4602860f6c089faa8c6022ff0f33655723e6abd
M1 65536 930da021cb0e0d09cd87bd13309dcf778587f579e2c36b556501ad665f514165
VA 256 19a6c1dc4e6d8bdeb03b75fb2efef010f92e0a1ff56db082697e23b7a4d28539
VB 256 34f34df72b9d4866463470e2fae9a228d91f19b261b1f12f74e2c56418f82808
C 131072 fa43239bcee7b97ca62f007cc68487560a39e19f74f3dde7486db3f98df8e471
manifest bf11db8c8eaae4724cb2984d8e472af4ff40ae02bbb432ef8ad5e5b98f453b6d
";

#[test]
fn synthetic_song_exports_to_pinned_neo_accepted_by_importer() {
    let song = pinned_synthetic_song();
    let built = rom::neogeo::build(&song, 0, None, compiler::Options::default()).unwrap();
    let (cartridge, neo_bytes) = export_music_cartridge(built).unwrap();
    assert_eq!(cartridge.image().manifest().to_text(), PINNED_MANIFEST);

    // Repeating export is deterministic.
    let again = export_music_neo(&song, 0, None).unwrap();
    assert_eq!(neo_bytes, again);

    // The .neo container parses cleanly and preserves metadata.
    let parsed = NeoFile::parse(&neo_bytes).unwrap();
    assert_eq!(parsed.ngh, rom::neogeo::DEFAULT_NGH);
    assert_eq!(parsed.name, "SYNTH NEOGEO");
    assert_eq!(parsed.manufacturer, "TOPSOUND");
    assert_eq!(parsed.year, rom::neogeo::DEFAULT_YEAR);
    assert!(parsed.vb.is_some());

    // The importer accepts the exported .neo against both an empty catalogue
    // and the built-in recipe catalogue, preserving the exact manifest digest.
    let empty = Catalogue::parse("").unwrap();
    let builtin = recipe::builtin().unwrap();
    for cat in [&empty, builtin] {
        let imported = Importer::new(cat).import_neo(&neo_bytes).unwrap();
        assert_eq!(imported.cartridge.recipe(), UNIDENTIFIED_RECIPE);
        assert_eq!(imported.cartridge.identity(), cartridge.identity());
        assert_eq!(
            imported.cartridge.image().manifest().to_text(),
            PINNED_MANIFEST
        );
        assert_eq!(imported.title.as_deref(), Some("SYNTH NEOGEO"));
        let re_exported = Exporter::new(cat)
            .export(
                &imported.cartridge,
                &NeoMetadata {
                    ngh: Some(rom::neogeo::DEFAULT_NGH),
                    name: Some("SYNTH NEOGEO".to_owned()),
                    manufacturer: Some("TOPSOUND".to_owned()),
                    year: Some(rom::neogeo::DEFAULT_YEAR),
                    genre: Some(0),
                    screenshot: Some(0),
                },
            )
            .unwrap();
        assert_eq!(re_exported, neo_bytes);
    }
}

#[test]
fn full_fourteen_channel_fixture_exports_and_imports_cleanly() {
    let song = format::read_song(include_str!(
        "../../top-music/tests/fixtures/neogeo.topsong"
    ))
    .unwrap();
    let neo_bytes = export_music_neo(&song, 0, None).unwrap();
    let builtin = recipe::builtin().unwrap();
    let imported = Importer::new(builtin).import_neo(&neo_bytes).unwrap();
    assert_eq!(imported.cartridge.recipe(), UNIDENTIFIED_RECIPE);
    assert_eq!(imported.cartridge.p().len(), rom::neogeo::P_LEN);
    assert_eq!(imported.cartridge.s().len(), rom::neogeo::S_LEN);
    assert_eq!(imported.cartridge.c().len(), rom::neogeo::C_LEN);
    assert!(imported.cartridge.vb().is_some());
    assert_eq!(
        imported.cartridge.identity(),
        Importer::new(builtin)
            .import_neo(&export_music_neo(&song, 0, None).unwrap())
            .unwrap()
            .cartridge
            .identity()
    );
}

#[test]
fn song_without_adpcm_b_exports_shared_v_and_imports_without_vb() {
    let mut song = pinned_synthetic_song();
    // Clear channel 13 (ADPCM-B) so V-B is omitted (V2 size = 0 in .neo).
    song.subsongs[0].patterns[13]
        .get_mut(&Id(0))
        .expect("ADPCM-B pattern")
        .fill(Row::default());
    let neo_bytes = export_music_neo(&song, 0, None).unwrap();
    let parsed = NeoFile::parse(&neo_bytes).unwrap();
    assert!(parsed.vb.is_none());
    let builtin = recipe::builtin().unwrap();
    let imported = Importer::new(builtin).import_neo(&neo_bytes).unwrap();
    assert_eq!(imported.cartridge.vb(), None);
}
