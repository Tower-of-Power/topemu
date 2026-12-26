// SPDX-License-Identifier: MPL-2.0
//! Integration tests for NEO-CMC42/CMC50 static transforms during content preparation (#912).
//!
//! Every archive here is synthetic. No test reads a ROM, BIOS or corpus file.
//! Real CORPUS0 per-region hashes are verified against MAME 0.289 in
//! `I-NG-QUAL` (`docs/process/neogeo-qual-matrix.tsv`, #1331/#1554).

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::fmt::Write as _;
use top_content::neogeo::{
    CMC50_M1_SIZE, Catalogue, CmcChip, CmcTitle, Collection, ImportError, Importer, MemoryStore,
    NeoFile, Unsupported, Via, apply_cmc_c, apply_cmc50_m1, derive_cmc_s,
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn sha1_hex(bytes: &[u8]) -> String {
    hex(&Sha1::digest(bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn step(name: &str, data: &[u8], op: &str) -> String {
    format!(
        "L\t{}\t{}\t{:08x}\t{name}\t\t{op}",
        sha1_hex(data),
        data.len(),
        crc32fast::hash(data),
    )
}

fn synthetic_c_region() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    // 256 KiB total (65,536 groups), split into two 128 KiB lane-interleaved members.
    let len = 0x1_0000usize * 4;
    let half = len / 2;
    let c1: Vec<u8> = (0..half)
        .map(|i| u8::try_from((i.wrapping_mul(29) ^ (i >> 7)) & 0xff).unwrap_or(0))
        .collect();
    let c2: Vec<u8> = (0..half)
        .map(|i| u8::try_from((i.wrapping_mul(43) ^ (i >> 6) ^ 0x5a) & 0xff).unwrap_or(0))
        .collect();
    let mut c_raw = vec![0_u8; len];
    for k in 0..half {
        c_raw[2 * k] = c1[k];
        c_raw[2 * k + 1] = c2[k];
    }
    (c1, c2, c_raw)
}

fn synthetic_m1_crypt_member() -> Vec<u8> {
    // 128 KiB member loaded at offset 0 of a zero-filled 512 KiB M1-crypt region.
    (0..0x2_0000usize)
        .map(|i| u8::try_from((i.wrapping_mul(19) ^ (i >> 8) ^ 0x33) & 0xff).unwrap_or(0))
        .collect()
}

#[test]
fn importer_runs_cmc42_c_then_derives_s_from_decrypted_c() {
    let p_raw = vec![0x12_u8, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
    let m1 = vec![0x00_u8, 0xf3, 0x76, 0xc9];
    let va = vec![0x10_u8; 16];
    let (c1, c2, c_raw) = synthetic_c_region();

    let mut expected_c = c_raw.clone();
    apply_cmc_c(&mut expected_c, CmcChip::Cmc42, CmcTitle::Garou.key()).unwrap();
    let expected_s = derive_cmc_s(&expected_c, 64).unwrap();

    let c_pin = sha256_hex(&expected_c);
    let s_pin = sha256_hex(&expected_s);
    let lines = [
        "R\tneogeo.cmc42s.r1\tcmc42s\t\t\trunnable\tstandard\t0\t253\t\tcmc42-c-06,cmc-s-64\t\t\tdraft"
            .to_owned(),
        "G\tP\t8\t".to_owned(),
        step("p1.p1", &p_raw, "WordSwap:0:8"),
        format!("G\tS\t64\t{s_pin}"),
        "L\t\t64\t\t\t\tFill:0:64:0".to_owned(),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &m1, "Copy:0:4"),
        "G\tVA\t16\t".to_owned(),
        step("v1.v1", &va, "Copy:0:16"),
        format!("G\tC\t{}\t{c_pin}", c_raw.len()),
        step("c1.c1", &c1, &format!("Lane2:0:{}", c1.len())),
        step("c2.c2", &c2, &format!("Lane2:1:{}", c2.len())),
    ];

    let store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("m1.m1", &m1)
        .with("v1.v1", &va)
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let loader = Importer::new(&catalogue);

    let imported = loader
        .import_set(None, &Collection::new("cmc42s.zip", &store))
        .unwrap();
    assert_eq!(imported.cartridge.c(), expected_c.as_slice());
    assert_eq!(imported.cartridge.s(), expected_s.as_slice());
}

#[test]
fn importer_runs_combined_cmc50_m1_c_s_and_pcm2_recipe() {
    let p_raw = vec![0x12_u8, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
    let m1_member = synthetic_m1_crypt_member();
    let mut m1_crypt_full = vec![0_u8; CMC50_M1_SIZE];
    m1_crypt_full[..m1_member.len()].copy_from_slice(&m1_member);
    let expected_m1 = apply_cmc50_m1(&m1_crypt_full).unwrap();

    let va_raw = vec![0_u8, 1, 2, 3, 4, 5, 6, 7];
    let expected_va = vec![4_u8, 5, 6, 7, 0, 1, 2, 3];

    let (c1, c2, c_raw) = synthetic_c_region();
    let mut expected_c = c_raw.clone();
    apply_cmc_c(&mut expected_c, CmcChip::Cmc50, CmcTitle::Mslug4.key()).unwrap();
    let expected_s = derive_cmc_s(&expected_c, 128).unwrap();

    let lines = [
        "R\tneogeo.cmccombo.r1\tcmccombo\t\t\trunnable\tstandard\t0\t263\t\tcmc50-m1,cmc50-c-31,cmc-s,pcm2-v1-8\t\t\tdraft"
            .to_owned(),
        "G\tP\t8\t".to_owned(),
        step("p1.p1", &p_raw, "WordSwap:0:8"),
        format!("G\tS\t128\t{}", sha256_hex(&expected_s)),
        "L\t\t128\t\t\t\tFill:0:128:0".to_owned(),
        format!("G\tM1-crypt\t{CMC50_M1_SIZE}\t{}", sha256_hex(&expected_m1)),
        step("m1.m1", &m1_member, &format!("Copy:0:{}", m1_member.len())),
        format!("G\tVA\t8\t{}", sha256_hex(&expected_va)),
        step("v1.v1", &va_raw, "Copy:0:8"),
        format!("G\tC\t{}\t{}", c_raw.len(), sha256_hex(&expected_c)),
        step("c1.c1", &c1, &format!("Lane2:0:{}", c1.len())),
        step("c2.c2", &c2, &format!("Lane2:1:{}", c2.len())),
    ];

    let store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("m1.m1", &m1_member)
        .with("v1.v1", &va_raw)
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let loader = Importer::new(&catalogue);

    let imported = loader
        .import_set(None, &Collection::new("cmccombo.zip", &store))
        .unwrap();
    assert_eq!(imported.cartridge.m1(), expected_m1.as_slice());
    assert_eq!(imported.cartridge.m1().len(), CMC50_M1_SIZE);
    assert!(imported.cartridge.m1()[0x2_0000..].iter().all(|&b| b == 0));
    assert_eq!(imported.cartridge.va(), expected_va.as_slice());
    assert_eq!(imported.cartridge.c(), expected_c.as_slice());
    assert_eq!(imported.cartridge.s(), expected_s.as_slice());
}

#[test]
fn importer_rejects_m1_crypt_without_cmc50_m1_and_reversed_cmc_s_order() {
    let p_raw = vec![0x12_u8, 0x34, 0x56, 0x78];
    let m1_member = synthetic_m1_crypt_member();
    let s = vec![0_u8; 32];
    let va = vec![0_u8; 8];
    let c = vec![0_u8; 16];

    let no_m1_transform = [
        "R\tneogeo.m1bad.r1\tm1bad\t\t\trunnable\tstandard\t0\t1\t\t\t\t\tdraft".to_owned(),
        "G\tP\t4\t".to_owned(),
        step("p1.p1", &p_raw, "Copy:0:4"),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &s, "Copy:0:32"),
        format!("G\tM1-crypt\t{CMC50_M1_SIZE}\t"),
        step("m1.m1", &m1_member, &format!("Copy:0:{}", m1_member.len())),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &va, "Copy:0:8"),
        "G\tC\t16\t".to_owned(),
        step("c1.c1", &c, "Copy:0:16"),
    ];
    let store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("s1.s1", &s)
        .with("m1.m1", &m1_member)
        .with("v1.v1", &va)
        .with("c1.c1", &c);
    let catalogue = Catalogue::parse(&no_m1_transform.join("\n")).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("m1bad.zip", &store))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::RecipeUnsupported {
            reason: Unsupported::ExtraRegion("M1-crypt"),
            ..
        }
    ));

    let reversed = [
        "R\tneogeo.rev.r1\trev\t\t\trunnable\tstandard\t0\t2\t\tcmc-s-32,cmc42-c-00\t\t\tdraft"
            .to_owned(),
        "G\tP\t4\t".to_owned(),
        step("p1.p1", &p_raw, "Copy:0:4"),
        "G\tS\t32\t".to_owned(),
        "L\t\t32\t\t\t\tFill:0:32:0".to_owned(),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &p_raw, "Copy:0:4"),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &va, "Copy:0:8"),
        "G\tC\t32\t".to_owned(),
        step("c1.c1", &s, "Copy:0:32"),
    ];
    let rev_store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("m1.m1", &p_raw)
        .with("v1.v1", &va)
        .with("c1.c1", &s);
    let rev_catalogue = Catalogue::parse(&reversed.join("\n")).unwrap();
    let err = Importer::new(&rev_catalogue)
        .import_set(None, &Collection::new("rev.zip", &rev_store))
        .unwrap_err();
    assert!(matches!(err, ImportError::BadRecipe { .. }));
}

#[test]
fn importer_checks_norm_sha256_against_post_transform_c_and_s() {
    let p_raw = vec![0x12_u8, 0x34, 0x56, 0x78];
    let m1 = vec![0x00_u8, 0xf3, 0x76, 0xc9];
    let va = vec![0x10_u8; 8];
    let (c1, c2, c_raw) = synthetic_c_region();

    // Pin pre-transform C hash; import must reject because CmcC ran first.
    let lines = [
        "R\tneogeo.cmcbad.r1\tcmcbad\t\t\trunnable\tstandard\t0\t3\t\tcmc42-c-00,cmc-s-32\t\t\tdraft"
            .to_owned(),
        "G\tP\t4\t".to_owned(),
        step("p1.p1", &p_raw, "Copy:0:4"),
        "G\tS\t32\t".to_owned(),
        "L\t\t32\t\t\t\tFill:0:32:0".to_owned(),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &m1, "Copy:0:4"),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &va, "Copy:0:8"),
        format!("G\tC\t{}\t{}", c_raw.len(), sha256_hex(&c_raw)),
        step("c1.c1", &c1, &format!("Lane2:0:{}", c1.len())),
        step("c2.c2", &c2, &format!("Lane2:1:{}", c2.len())),
    ];
    let store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("m1.m1", &m1)
        .with("v1.v1", &va)
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("cmcbad.zip", &store))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::NormalizedMismatch { region: "C", .. }
    ));
}

#[test]
fn neo_import_accepts_already_normalized_cmc_regions_without_retransforming() {
    let p_norm = vec![0x34_u8, 0x12, 0x78, 0x56];
    let s_norm = vec![0x22_u8; 32];
    let m1_norm = vec![0x33_u8; 16];
    let va_norm = vec![0x44_u8; 8];
    let c_norm = vec![0x55_u8; 128];

    let lines = [
        "R\tneogeo.cmcneo.r1\tcmcneo\t\t\trunnable\tstandard\t0\t257\t\tcmc50-m1,cmc50-c-00,cmc-s-32\t\t\tdraft"
            .to_owned(),
        format!("G\tP\t4\t{}", sha256_hex(&p_norm)),
        step("p1.p1", &p_norm, "Copy:0:4"),
        format!("G\tS\t32\t{}", sha256_hex(&s_norm)),
        "L\t\t32\t\t\t\tFill:0:32:0".to_owned(),
        format!("G\tM1\t16\t{}", sha256_hex(&m1_norm)),
        step("m1.m1", &m1_norm, "Copy:0:16"),
        format!("G\tVA\t8\t{}", sha256_hex(&va_norm)),
        step("v1.v1", &va_norm, "Copy:0:8"),
        format!("G\tC\t128\t{}", sha256_hex(&c_norm)),
        step("c1.c1", &c_norm, "Copy:0:128"),
    ];
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let loader = Importer::new(&catalogue);

    let neo = NeoFile {
        ngh: 257,
        year: 2000,
        genre: 0,
        screenshot: 0,
        name: "Synthetic CMC".to_owned(),
        manufacturer: "Test".to_owned(),
        p: p_norm,
        s: s_norm.clone(),
        m1: m1_norm.clone(),
        va: va_norm,
        vb: None,
        c: c_norm.clone(),
    };
    let encoded = neo.encode().unwrap();
    let imported = loader.import_neo(&encoded).unwrap();
    assert_eq!(imported.via, Some(Via::NormalizedHash));
    assert_eq!(imported.cartridge.s(), s_norm.as_slice());
    assert_eq!(imported.cartridge.m1(), m1_norm.as_slice());
    assert_eq!(imported.cartridge.c(), c_norm.as_slice());
}
