// SPDX-License-Identifier: MPL-2.0
//! Integration tests for NEO-PCM2 V-ROM transforms during content preparation (#917).
//!
//! Every archive here is synthetic. No test reads a ROM, BIOS or corpus file.
//! Real CORPUS0 V-A/V-B hashes are verified against MAME 0.289 in `I-NG-QUAL`
//! (`docs/process/neogeo-qual-matrix.tsv`, #1331/#1554).

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::fmt::Write as _;
use top_content::neogeo::{
    Catalogue, Collection, ImportError, Importer, MemoryStore, NeoFile, PCM2_V2_SPAN, Unsupported,
    Via,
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

fn build_recipe(
    set: &str,
    transforms: &str,
    va: &[u8],
    va_norm_hash: &str,
    pin_other_regions: bool,
) -> (String, MemoryStore, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let p_raw = vec![0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
    let p_norm = vec![0x34, 0x12, 0x78, 0x56, 0xbc, 0x9a, 0xf0, 0xde];
    let s: Vec<u8> = (0_u8..32).collect();
    let m1 = vec![0x00, 0xf3, 0x76, 0xc9];
    let c1 = vec![0x11_u8; 64];
    let c2 = vec![0x22_u8; 64];
    let mut c_norm = vec![0_u8; 128];
    for k in 0..64 {
        c_norm[2 * k] = c1[k];
        c_norm[2 * k + 1] = c2[k];
    }

    let p_pin = if pin_other_regions {
        sha256_hex(&p_norm)
    } else {
        String::new()
    };
    let s_pin = if pin_other_regions {
        sha256_hex(&s)
    } else {
        String::new()
    };
    let m1_pin = if pin_other_regions {
        sha256_hex(&m1)
    } else {
        String::new()
    };
    let c_pin = if pin_other_regions {
        sha256_hex(&c_norm)
    } else {
        String::new()
    };

    let lines = [
        format!(
            "R\tneogeo.{set}.r1\t{set}\t\t\trunnable\tstandard\t0\t263\t\t{transforms}\t\t\tdraft"
        ),
        format!("G\tP\t8\t{p_pin}"),
        step("p1.p1", &p_raw, "WordSwap:0:8"),
        format!("G\tS\t32\t{s_pin}"),
        step("s1.s1", &s, "Copy:0:32"),
        format!("G\tM1\t4\t{m1_pin}"),
        step("m1.m1", &m1, "Copy:0:4"),
        format!("G\tVA\t{}\t{va_norm_hash}", va.len()),
        step("v1.v1", va, &format!("Copy:0:{}", va.len())),
        format!("G\tC\t128\t{c_pin}"),
        step("c1.c1", &c1, "Lane2:0:64"),
        step("c2.c2", &c2, "Lane2:1:64"),
    ];

    let store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("s1.s1", &s)
        .with("m1.m1", &m1)
        .with("v1.v1", va)
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);

    (lines.join("\n"), store, p_norm, s, m1, c_norm)
}

#[test]
fn importer_applies_pcm2_v1_transforms_before_norm_hash_check() {
    let raw_va: Vec<u8> = (0_u8..32).collect();
    let cases: [(&str, Vec<u8>); 3] = [
        (
            "pcm2-v1-4",
            vec![
                2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13, 18, 19, 16, 17, 22, 23, 20,
                21, 26, 27, 24, 25, 30, 31, 28, 29,
            ],
        ),
        (
            "pcm2-v1-8",
            vec![
                4, 5, 6, 7, 0, 1, 2, 3, 12, 13, 14, 15, 8, 9, 10, 11, 20, 21, 22, 23, 16, 17, 18,
                19, 28, 29, 30, 31, 24, 25, 26, 27,
            ],
        ),
        (
            "pcm2-v1-16",
            vec![
                8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7, 24, 25, 26, 27, 28, 29, 30,
                31, 16, 17, 18, 19, 20, 21, 22, 23,
            ],
        ),
    ];

    for (token, expected_va) in cases {
        let pin = sha256_hex(&expected_va);
        let (text, store, ..) = build_recipe("pcmv1", token, &raw_va, &pin, false);
        let catalogue = Catalogue::parse(&text).unwrap();
        let loader = Importer::new(&catalogue);
        let collection = Collection::new("pcmv1.zip", &store);

        let imported = loader.import_set(None, &collection).unwrap();
        assert_eq!(imported.cartridge.va(), expected_va.as_slice());
        assert_eq!(imported.cartridge.vb(), None);
    }
}

#[test]
fn importer_checks_norm_sha256_against_post_transform_va() {
    let raw_va = vec![0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07];
    // Pin the *pre-transform* hash; import must reject because PCM2 ran first.
    let wrong_pin = sha256_hex(&raw_va);
    let (text, store, ..) = build_recipe("pcmbad", "pcm2-v1-8", &raw_va, &wrong_pin, false);
    let catalogue = Catalogue::parse(&text).unwrap();
    let loader = Importer::new(&catalogue);
    let collection = Collection::new("pcmbad.zip", &store);

    let err = loader.import_set(None, &collection).unwrap_err();
    assert!(matches!(
        err,
        ImportError::NormalizedMismatch { region: "VA", .. }
    ));
}

#[test]
fn importer_applies_pcm2_v2_during_set_import() {
    let raw_va: Vec<u8> = (0..PCM2_V2_SPAN)
        .map(|i| u8::try_from((i.wrapping_mul(31) ^ (i >> 9)) & 0xff).unwrap_or(0))
        .collect();
    let (text, store, ..) = build_recipe("pcmv2", "pcm2-v2-0", &raw_va, "", false);
    let catalogue = Catalogue::parse(&text).unwrap();
    let loader = Importer::new(&catalogue);
    let collection = Collection::new("pcmv2.zip", &store);

    let imported = loader.import_set(None, &collection).unwrap();
    let va = imported.cartridge.va();
    assert_eq!(va.len(), PCM2_V2_SPAN);
    assert_eq!(imported.cartridge.vb(), None);
    // Variant 0 (kof2002): src_offset = 0, addr_xor = 0x0a5000, data_xor[0] = 0xf9.
    // i = 0 -> dest = 0x0a5000, src = 0.
    assert_eq!(va[0x000a_5000], raw_va[0] ^ 0xf9);
    // i = 1 -> swap_0_16(1) = 0x010000 -> dest = 0x0b5000, src = 1, dest & 7 = 0.
    assert_eq!(va[0x000b_5000], raw_va[1] ^ 0xf9);
    // i = 0x010000 -> swap_0_16(0x010000) = 1 -> dest = 0x0a5001, src = 0x010000, key[1] = 0xe0.
    assert_eq!(va[0x000a_5001], raw_va[0x0001_0000] ^ 0xe0);
}

#[test]
fn importer_still_rejects_unimplemented_transforms_alongside_pcm2() {
    let raw_va = vec![0_u8; 16];
    let (text, store, ..) = build_recipe("combo", "sma-kof99,pcm2-v1-8", &raw_va, "", false);
    let catalogue = Catalogue::parse(&text).unwrap();
    let loader = Importer::new(&catalogue);
    let collection = Collection::new("combo.zip", &store);

    let err = loader.import_set(None, &collection).unwrap_err();
    assert!(matches!(
        err,
        ImportError::RecipeUnsupported {
            reason: Unsupported::Transform(ref name),
            ..
        } if name == "sma-kof99"
    ));
}

#[test]
fn importer_rejects_malformed_va_sizes_for_pcm2() {
    let unaligned_va = vec![0xaa_u8; 12];
    let (text, store, ..) = build_recipe("badv1", "pcm2-v1-8", &unaligned_va, "", false);
    let catalogue = Catalogue::parse(&text).unwrap();
    let loader = Importer::new(&catalogue);
    let err = loader
        .import_set(None, &Collection::new("badv1.zip", &store))
        .unwrap_err();
    assert!(matches!(err, ImportError::BadRecipe { .. }));

    let short_va = vec![0xbb_u8; 32];
    let (text, store, ..) = build_recipe("badv2", "pcm2-v2-1", &short_va, "", false);
    let catalogue = Catalogue::parse(&text).unwrap();
    let loader = Importer::new(&catalogue);
    let err = loader
        .import_set(None, &Collection::new("badv2.zip", &store))
        .unwrap_err();
    assert!(matches!(err, ImportError::BadRecipe { .. }));
}

#[test]
fn neo_import_accepts_already_normalized_pcm2_regions_without_retransforming() {
    let raw_va = vec![0, 1, 2, 3, 4, 5, 6, 7];
    let norm_va = vec![4, 5, 6, 7, 0, 1, 2, 3];
    let va_pin = sha256_hex(&norm_va);
    let (text, _store, p_norm, s, m1, c_norm) =
        build_recipe("pcmneo", "pcm2-v1-8", &raw_va, &va_pin, true);
    let catalogue = Catalogue::parse(&text).unwrap();
    let loader = Importer::new(&catalogue);

    let neo = NeoFile {
        ngh: 263,
        year: 2002,
        genre: 0,
        screenshot: 0,
        name: "Synthetic PCM2".to_owned(),
        manufacturer: "Test".to_owned(),
        p: p_norm,
        s,
        m1,
        va: norm_va.clone(),
        vb: None,
        c: c_norm,
    };
    let encoded = neo.encode().unwrap();

    let imported = loader.import_neo(&encoded).unwrap();
    assert_eq!(imported.via, Some(Via::NormalizedHash));
    assert_eq!(imported.cartridge.va(), norm_va.as_slice());
    assert_eq!(imported.cartridge.vb(), None);
}
