// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the KOF2002-family `K2k2P` transform during content
//! preparation (#919).
//!
//! Every archive here is synthetic. No test reads a ROM, BIOS or corpus file.
//! Real CORPUS0 `P` hashes are verified against MAME 0.289 in `I-NG-QUAL`
//! (`docs/process/neogeo-qual-matrix.tsv`, #1331/#1554); interactive gameplay
//! past title screen remains in the owner demo checklist (#1263).

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::fmt::Write as _;
use top_content::neogeo::{
    CMC50_M1_SIZE, Catalogue, CmcChip, CmcTitle, Collection, ImportError, Importer,
    K2K2_BLOCK_BYTES, K2K2_ORDER_A_BASE, K2K2_ORDER_A_SPAN, K2K2_ORDER_BC_SPAN, K2k2Order,
    MemoryStore, NeoFile, PCM2_V2_SPAN, Pcm2V2Variant, Unsupported, Via, apply_cmc_c,
    apply_cmc50_m1, apply_k2k2_p, apply_pcm2_v2, derive_cmc_s,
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

/// Build a synthetic `P` region with distinct markers per 512 KiB block.
fn synthetic_p_blocks(len: usize) -> Vec<u8> {
    let mut buf = vec![0_u8; len];
    for (block_idx, block) in buf
        .as_chunks_mut::<K2K2_BLOCK_BYTES>()
        .0
        .iter_mut()
        .enumerate()
    {
        let id = u8::try_from(block_idx & 0xff).unwrap_or(0);
        block.fill(id ^ 0x5a);
        block[0] = id;
        block[1] = id.wrapping_mul(17).wrapping_add(3);
        block[K2K2_BLOCK_BYTES - 2] = !id;
        block[K2K2_BLOCK_BYTES - 1] = id.wrapping_add(0x33);
    }
    buf
}

fn word_swap_copy(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for pair in out.as_chunks_mut::<2>().0 {
        pair.swap(0, 1);
    }
    out
}

fn synthetic_c_region() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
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
    (0..0x2_0000usize)
        .map(|i| u8::try_from((i.wrapping_mul(19) ^ (i >> 8) ^ 0x33) & 0xff).unwrap_or(0))
        .collect()
}

fn synthetic_va_16_mib() -> Vec<u8> {
    (0..PCM2_V2_SPAN)
        .map(|i| u8::try_from((i.wrapping_mul(31) ^ (i >> 9) ^ 0x71) & 0xff).unwrap_or(0))
        .collect()
}

fn build_simple_p_recipe(
    set: &str,
    transforms: &str,
    p_member: &[u8],
    p_op: &str,
    p_pin: &str,
) -> (String, MemoryStore) {
    let s = vec![0_u8; 32];
    let m1 = vec![0x00_u8, 0xf3, 0x76, 0xc9];
    let va = vec![0x11_u8; 16];
    let c = vec![0x22_u8; 128];
    let lines = [
        format!(
            "R\tneogeo.{set}.r1\t{set}\t\t\trunnable\tstandard\t0\t265\t\t{transforms}\t\t\tdraft"
        ),
        format!("G\tP\t{}\t{p_pin}", p_member.len()),
        step("p1.p1", p_member, p_op),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &s, "Copy:0:32"),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &m1, "Copy:0:4"),
        "G\tVA\t16\t".to_owned(),
        step("v1.v1", &va, "Copy:0:16"),
        "G\tC\t128\t".to_owned(),
        step("c1.c1", &c, "Copy:0:128"),
    ];
    let store = MemoryStore::new()
        .with("p1.p1", p_member)
        .with("s1.s1", &s)
        .with("m1.m1", &m1)
        .with("v1.v1", &va)
        .with("c1.c1", &c);
    (lines.join("\n"), store)
}

#[test]
fn importer_runs_full_kof2002_recipe_with_cmc50_pcm2_v2_and_k2k2_p_a() {
    // Full KOF2002-family recipe: K2k2P(A) + Cmc50M1 + CmcC(50, 0xec) + CmcS + Pcm2V2(0).
    let p_be_raw = synthetic_p_blocks(K2K2_ORDER_A_SPAN);
    let p_member = word_swap_copy(&p_be_raw);
    let mut expected_p = p_be_raw.clone();
    apply_k2k2_p(&mut expected_p, K2k2Order::A).unwrap();

    let m1_member = synthetic_m1_crypt_member();
    let mut m1_crypt_full = vec![0_u8; CMC50_M1_SIZE];
    m1_crypt_full[..m1_member.len()].copy_from_slice(&m1_member);
    let expected_m1 = apply_cmc50_m1(&m1_crypt_full).unwrap();

    let va_raw = synthetic_va_16_mib();
    let mut expected_va = va_raw.clone();
    apply_pcm2_v2(&mut expected_va, Pcm2V2Variant::V0).unwrap();

    let (c1, c2, c_raw) = synthetic_c_region();
    let mut expected_c = c_raw.clone();
    apply_cmc_c(&mut expected_c, CmcChip::Cmc50, CmcTitle::Kof2002.key()).unwrap();
    let expected_s = derive_cmc_s(&expected_c, 128).unwrap();

    let lines = [
        "R\tneogeo.k2k2combo.r1\tk2k2combo\t\t\trunnable\tstandard\t0\t265\t\tk2k2-p-a,cmc50-m1,cmc50-c-ec,cmc-s,pcm2-v2-0\t\t\tdraft"
            .to_owned(),
        format!("G\tP\t{}\t{}", p_member.len(), sha256_hex(&expected_p)),
        step("p1.p1", &p_member, &format!("WordSwap:0:{}", p_member.len())),
        format!("G\tS\t128\t{}", sha256_hex(&expected_s)),
        "L\t\t128\t\t\t\tFill:0:128:0".to_owned(),
        format!("G\tM1-crypt\t{CMC50_M1_SIZE}\t{}", sha256_hex(&expected_m1)),
        step("m1.m1", &m1_member, &format!("Copy:0:{}", m1_member.len())),
        format!("G\tVA\t{}\t{}", va_raw.len(), sha256_hex(&expected_va)),
        step("v1.v1", &va_raw, &format!("Copy:0:{}", va_raw.len())),
        format!("G\tC\t{}\t{}", c_raw.len(), sha256_hex(&expected_c)),
        step("c1.c1", &c1, &format!("Lane2:0:{}", c1.len())),
        step("c2.c2", &c2, &format!("Lane2:1:{}", c2.len())),
    ];
    let store = MemoryStore::new()
        .with("p1.p1", &p_member)
        .with("m1.m1", &m1_member)
        .with("v1.v1", &va_raw)
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);

    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let imported = Importer::new(&catalogue)
        .import_set(None, &Collection::new("k2k2combo.zip", &store))
        .unwrap();

    assert_eq!(imported.cartridge.p(), expected_p.as_slice());
    assert_eq!(
        &imported.cartridge.p()[..K2K2_ORDER_A_BASE],
        &p_be_raw[..K2K2_ORDER_A_BASE]
    );
    assert_eq!(imported.cartridge.s(), expected_s.as_slice());
    assert_eq!(imported.cartridge.m1(), expected_m1.as_slice());
    assert_eq!(imported.cartridge.va(), expected_va.as_slice());
    assert_eq!(imported.cartridge.vb(), None);
    assert_eq!(imported.cartridge.c(), expected_c.as_slice());
}

#[test]
fn importer_handles_order_a_trailing_bytes_and_orders_b_and_c() {
    // Order A with one extra trailing 512 KiB block: trailing block stays untouched.
    let p_a_raw = synthetic_p_blocks(K2K2_ORDER_A_SPAN + K2K2_BLOCK_BYTES);
    let mut expected_a = p_a_raw.clone();
    apply_k2k2_p(&mut expected_a, K2k2Order::A).unwrap();
    let (text_a, store_a) = build_simple_p_recipe(
        "k2k2atrail",
        "k2k2-p-a",
        &p_a_raw,
        &format!("Copy:0:{}", p_a_raw.len()),
        &sha256_hex(&expected_a),
    );
    let catalogue_a = Catalogue::parse(&text_a).unwrap();
    let imported_a = Importer::new(&catalogue_a)
        .import_set(None, &Collection::new("k2k2atrail.zip", &store_a))
        .unwrap();
    assert_eq!(imported_a.cartridge.p(), expected_a.as_slice());
    assert_eq!(
        &imported_a.cartridge.p()[K2K2_ORDER_A_SPAN..],
        &p_a_raw[K2K2_ORDER_A_SPAN..]
    );

    // Orders B and C over 8 MiB.
    for (set, order) in [("k2k2b", K2k2Order::B), ("k2k2c", K2k2Order::C)] {
        let p_raw = synthetic_p_blocks(K2K2_ORDER_BC_SPAN);
        let mut expected_p = p_raw.clone();
        apply_k2k2_p(&mut expected_p, order).unwrap();
        let (text, store) = build_simple_p_recipe(
            set,
            order.token(),
            &p_raw,
            &format!("Copy:0:{}", p_raw.len()),
            &sha256_hex(&expected_p),
        );
        let catalogue = Catalogue::parse(&text).unwrap();
        let imported = Importer::new(&catalogue)
            .import_set(None, &Collection::new(&format!("{set}.zip"), &store))
            .unwrap();
        assert_eq!(imported.cartridge.p(), expected_p.as_slice());
    }
}

#[test]
fn importer_checks_norm_sha256_against_post_transform_p() {
    let p_raw = synthetic_p_blocks(K2K2_ORDER_A_SPAN);
    // Pin the pre-transform P hash; import must reject because K2k2P ran first.
    let (text, store) = build_simple_p_recipe(
        "k2k2bad",
        "k2k2-p-a",
        &p_raw,
        &format!("Copy:0:{}", p_raw.len()),
        &sha256_hex(&p_raw),
    );
    let catalogue = Catalogue::parse(&text).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("k2k2bad.zip", &store))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::NormalizedMismatch { region: "P", .. }
    ));
}

#[test]
fn importer_rejects_short_unaligned_and_duplicate_k2k2_p_recipes() {
    let short_p = vec![0xaa_u8; K2K2_ORDER_A_SPAN - K2K2_BLOCK_BYTES];
    let (text, store) = build_simple_p_recipe(
        "k2k2short",
        "k2k2-p-a",
        &short_p,
        &format!("Copy:0:{}", short_p.len()),
        "",
    );
    let catalogue = Catalogue::parse(&text).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("k2k2short.zip", &store))
        .unwrap_err();
    assert!(matches!(err, ImportError::BadRecipe { .. }));

    let unaligned_p = vec![0xbb_u8; K2K2_ORDER_A_SPAN + 2];
    let (text, store) = build_simple_p_recipe(
        "k2k2align",
        "k2k2-p-a",
        &unaligned_p,
        &format!("Copy:0:{}", unaligned_p.len()),
        "",
    );
    let catalogue = Catalogue::parse(&text).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("k2k2align.zip", &store))
        .unwrap_err();
    assert!(matches!(err, ImportError::BadRecipe { .. }));

    let valid_p = vec![0xcc_u8; K2K2_ORDER_A_SPAN];
    let (text, store) = build_simple_p_recipe(
        "k2k2dup",
        "k2k2-p-a,k2k2-p-a",
        &valid_p,
        &format!("Copy:0:{}", valid_p.len()),
        "",
    );
    let catalogue = Catalogue::parse(&text).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("k2k2dup.zip", &store))
        .unwrap_err();
    assert!(matches!(err, ImportError::BadRecipe { .. }));
}

#[test]
fn importer_still_rejects_unimplemented_transforms_alongside_k2k2() {
    let p_raw = vec![0_u8; K2K2_ORDER_A_SPAN];
    let (text, store) = build_simple_p_recipe(
        "k2k2pvc",
        "k2k2-p-a,bootleg-unimplemented-p",
        &p_raw,
        &format!("Copy:0:{}", p_raw.len()),
        "",
    );
    let catalogue = Catalogue::parse(&text).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("k2k2pvc.zip", &store))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::RecipeUnsupported {
            reason: Unsupported::Transform(ref name),
            ..
        } if name == "bootleg-unimplemented-p"
    ));
}

#[test]
fn neo_import_accepts_already_normalized_k2k2_regions_without_retransforming() {
    let p_norm = synthetic_p_blocks(K2K2_ORDER_A_SPAN);
    let s_norm = vec![0x22_u8; 32];
    let m1_norm = vec![0x33_u8; 16];
    let va_norm = vec![0x44_u8; 8];
    let c_norm = vec![0x55_u8; 128];

    let lines = [
        "R\tneogeo.k2k2neo.r1\tk2k2neo\t\t\trunnable\tstandard\t0\t265\t\tk2k2-p-a\t\t\tdraft"
            .to_owned(),
        format!("G\tP\t{}\t{}", p_norm.len(), sha256_hex(&p_norm)),
        step("p1.p1", &p_norm, &format!("Copy:0:{}", p_norm.len())),
        format!("G\tS\t32\t{}", sha256_hex(&s_norm)),
        step("s1.s1", &s_norm, "Copy:0:32"),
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
        ngh: 265,
        year: 2002,
        genre: 0,
        screenshot: 0,
        name: "Synthetic K2K2".to_owned(),
        manufacturer: "Test".to_owned(),
        p: p_norm.clone(),
        s: s_norm,
        m1: m1_norm,
        va: va_norm,
        vb: None,
        c: c_norm,
    };
    let encoded = neo.encode().unwrap();
    let imported = loader.import_neo(&encoded).unwrap();
    assert_eq!(imported.via, Some(Via::NormalizedHash));
    assert_eq!(imported.cartridge.p(), p_norm.as_slice());
}
