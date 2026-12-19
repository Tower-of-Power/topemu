// SPDX-License-Identifier: MPL-2.0
//! Tests separating Neo Geo `RetroAchievements` identification from TopEmu's
//! verified set identity (#960).
//!
//! Every archive, `.neo`, and prepared image here is synthetic. No ROM, BIOS,
//! or corpus file is read.

use sha1::{Digest as _, Sha1};
use std::fmt::Write as _;
use top_content::neogeo::{
    AchievementIdentity, AchievementSource, Catalogue, Collection, Importer, MemoryStore,
    NEO_HEADER_BYTES, NEO_MAX_HASH_BYTES, NeoFile, PreparedImage, RA_CONSOLE_ARCADE, Region,
};

fn pattern(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add(u8::try_from(i % 251).unwrap().wrapping_mul(7)))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn sha1_hex(bytes: &[u8]) -> String {
    hex(&Sha1::digest(bytes))
}

fn step(name: &str, data: &[u8], op: &str) -> String {
    format!(
        "L\t{}\t{}\t{:08x}\t{name}\t\t{op}",
        sha1_hex(data),
        data.len(),
        crc32fast::hash(data)
    )
}

struct Fixture {
    p1: Vec<u8>,
    p1_other: Vec<u8>,
    s1: Vec<u8>,
    m1: Vec<u8>,
    v1: Vec<u8>,
    c1: Vec<u8>,
    c2: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            p1: pattern(1, 8),
            p1_other: pattern(9, 8),
            s1: pattern(3, 32),
            m1: pattern(4, 4),
            v1: pattern(5, 8),
            c1: pattern(6, 128),
            c2: pattern(7, 128),
        }
    }

    fn normalized_p(p1: &[u8]) -> Vec<u8> {
        let mut p = p1.to_vec();
        for pair in p.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        p
    }

    fn normalized_c(&self) -> Vec<u8> {
        let mut c = vec![0; 256];
        for k in 0..128 {
            c[2 * k] = self.c1[k];
            c[2 * k + 1] = self.c2[k];
        }
        c
    }

    fn archive(&self, p1: &[u8]) -> MemoryStore {
        MemoryStore::new()
            .with("p1.p1", p1)
            .with("s1.s1", &self.s1)
            .with("m1.m1", &self.m1)
            .with("v1.v1", &self.v1)
            .with("c1.c1", &self.c1)
            .with("c2.c2", &self.c2)
    }

    fn recipe(&self, set: &str, p1: &[u8], ngh: &str) -> String {
        let lines = vec![
            format!("R\tneogeo.{set}.r1\t{set}\t\t\trunnable\tstandard\t0\t{ngh}\t\t\t\t\tdraft"),
            "G\tP\t8\t".to_owned(),
            step("p1.p1", p1, "WordSwap:0:8"),
            "G\tS\t32\t".to_owned(),
            step("s1.s1", &self.s1, "Copy:0:32"),
            "G\tM1\t4\t".to_owned(),
            step("m1.m1", &self.m1, "Copy:0:4"),
            "G\tVA\t8\t".to_owned(),
            step("v1.v1", &self.v1, "Copy:0:8"),
            "G\tC\t256\t".to_owned(),
            step("c1.c1", &self.c1, "Lane2:0:128"),
            step("c2.c2", &self.c2, "Lane2:1:128"),
        ];
        lines.join("\n")
    }

    fn neo(&self, p1: &[u8], ngh: u32, name: &str, year: u32) -> Vec<u8> {
        NeoFile {
            ngh,
            year,
            genre: 1,
            screenshot: 0,
            name: name.to_owned(),
            manufacturer: "SYNTH".to_owned(),
            p: Self::normalized_p(p1),
            s: self.s1.clone(),
            m1: self.m1.clone(),
            va: self.v1.clone(),
            vb: None,
            c: self.normalized_c(),
        }
        .encode()
        .unwrap()
    }

    fn prepared(&self, recipe_id: &str, p1: &[u8]) -> Vec<u8> {
        let mut image = PreparedImage::new(recipe_id, 0).unwrap();
        image.set_region(Region::P, Self::normalized_p(p1)).unwrap();
        image.set_region(Region::S, self.s1.clone()).unwrap();
        image.set_region(Region::M1, self.m1.clone()).unwrap();
        image.set_region(Region::VA, self.v1.clone()).unwrap();
        image.set_region(Region::C, self.normalized_c()).unwrap();
        image.encode().unwrap()
    }
}

#[test]
fn import_paths_map_to_distinct_achievement_sources() {
    let fixture = Fixture::new();
    let store = fixture.archive(&fixture.p1);

    let zip_col = Collection::new("alpha.zip", &store);
    let zip_id = AchievementIdentity::for_set(&zip_col);
    assert_eq!(zip_id.console_id, Some(RA_CONSOLE_ARCADE));
    assert_eq!(RA_CONSOLE_ARCADE, 27);
    assert!(zip_id.is_supported());
    assert!(!zip_id.is_content_hashed());
    assert_eq!(zip_id.arcade_name(), Some("alpha.zip"));

    let sevenz_col = Collection::new("alpha.7z", &store);
    assert_eq!(
        AchievementIdentity::for_set(&sevenz_col).arcade_name(),
        Some("alpha.7z")
    );

    let dir_col = Collection::new("alpha", &store);
    assert_eq!(
        AchievementIdentity::for_set(&dir_col).arcade_name(),
        Some("alpha")
    );

    let neo_bytes = fixture.neo(&fixture.p1, 0x0901, "Alpha", 1995);
    let neo_id = AchievementIdentity::for_file(&neo_bytes);
    assert_eq!(neo_id, AchievementIdentity::for_neo());
    assert_eq!(neo_id.console_id, Some(RA_CONSOLE_ARCADE));
    assert!(neo_id.is_supported());
    assert!(neo_id.is_content_hashed());
    assert_eq!(neo_id.arcade_name(), None);
    assert_eq!(
        neo_id.source,
        AchievementSource::NeoContent {
            payload_offset: NEO_HEADER_BYTES,
            max_bytes: NEO_MAX_HASH_BYTES,
        }
    );
    assert_ne!(zip_id, neo_id);

    let prep_bytes = fixture.prepared("neogeo.alpha.r1", &fixture.p1);
    let prep_id = AchievementIdentity::for_file(&prep_bytes);
    assert_eq!(prep_id, AchievementIdentity::for_prepared());
    assert_eq!(prep_id.console_id, None);
    assert!(!prep_id.is_supported());
    assert!(!prep_id.is_content_hashed());
    assert_eq!(prep_id.arcade_name(), None);

    assert_eq!(
        AchievementIdentity::for_file(b"not-a-neo"),
        AchievementIdentity::for_prepared()
    );
}

#[test]
fn verified_set_identity_stays_separate_from_achievement_identification() {
    let fixture = Fixture::new();
    let catalogue_text = [
        fixture.recipe("alpha", &fixture.p1, ""),
        fixture.recipe("beta", &fixture.p1_other, ""),
    ]
    .join("\n");
    let catalogue = Catalogue::parse(&catalogue_text).unwrap();
    let importer = Importer::new(&catalogue);

    // Same archive contents under two filenames: verified set identity matches,
    // arcade achievement identifier differs.
    let alpha_store = fixture.archive(&fixture.p1);
    let col_a = Collection::new("alpha.zip", &alpha_store);
    let col_renamed = Collection::new("renamed.zip", &alpha_store);
    let imported_a = importer.import_set(None, &col_a).unwrap();
    let imported_renamed = importer.import_set(None, &col_renamed).unwrap();
    assert_eq!(
        imported_a.cartridge.identity(),
        imported_renamed.cartridge.identity()
    );
    assert_ne!(
        AchievementIdentity::for_set(&col_a),
        AchievementIdentity::for_set(&col_renamed)
    );

    // Different verified ROM set under the same archive name: arcade identifier
    // matches while TopEmu's verified identity differs.
    let beta_store = fixture.archive(&fixture.p1_other);
    let col_same_name_beta = Collection::new("alpha.zip", &beta_store);
    let imported_beta = importer
        .import_set(Some("beta"), &col_same_name_beta)
        .unwrap();
    assert_eq!(
        AchievementIdentity::for_set(&col_a),
        AchievementIdentity::for_set(&col_same_name_beta)
    );
    assert_ne!(
        imported_a.cartridge.identity(),
        imported_beta.cartridge.identity()
    );

    // Same .neo payload with altered header metadata: verified identity and
    // achievement source descriptor both stay identical.
    let neo_one = fixture.neo(&fixture.p1, 0x0902, "Title One", 1994);
    let neo_two = fixture.neo(&fixture.p1, 0x0902, "Title Two", 2026);
    let imported_neo_one = importer.import_file(&neo_one).unwrap();
    let imported_neo_two = importer.import_file(&neo_two).unwrap();
    assert_eq!(
        imported_neo_one.cartridge.identity(),
        imported_neo_two.cartridge.identity()
    );
    assert_eq!(
        AchievementIdentity::for_file(&neo_one),
        AchievementIdentity::for_file(&neo_two)
    );

    // Prepared image keeps the same verified identity as its archive import
    // while carrying no rcheevos identification path.
    let prep = fixture.prepared("neogeo.alpha.r1", &fixture.p1);
    let imported_prep = importer.import_file(&prep).unwrap();
    assert_eq!(
        imported_a.cartridge.identity(),
        imported_prep.cartridge.identity()
    );
    assert_ne!(
        AchievementIdentity::for_set(&col_a),
        AchievementIdentity::for_file(&prep)
    );
}
