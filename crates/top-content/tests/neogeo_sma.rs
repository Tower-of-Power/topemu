// SPDX-License-Identifier: MPL-2.0
//! Integration tests for NEO-SMA `SmaP` load-time transforms during content preparation (#914).
//!
//! Every archive here is synthetic. No test reads a ROM, BIOS or corpus file.
//! Real CORPUS0 per-region hashes are verified against MAME 0.289 in
//! `I-NG-QUAL` (`docs/process/neogeo-qual-matrix.tsv`, #1331/#1554).

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::fmt::Write as _;
use top_content::neogeo::{
    Catalogue, Collection, ImportError, Importer, MemoryStore, SMA_P_BYTES, SmaVariant,
    Unsupported, Via, descramble_sma_p,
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

fn synthetic_p_payload(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| u8::try_from((i.wrapping_mul(37) ^ (i >> 9) ^ 0x4b) & 0xff).unwrap_or(0))
        .collect()
}

#[test]
fn importer_gates_sma_device_and_runs_sma_p_before_normalized_hash_check() {
    let chip_data = synthetic_p_payload(0x04_0000);
    let enc_data = synthetic_p_payload(0x80_0000);
    let mut expected_p = vec![0_u8; SMA_P_BYTES];
    expected_p[0x0c_0000..0x10_0000].copy_from_slice(&chip_data);
    expected_p[0x10_0000..0x90_0000].copy_from_slice(&enc_data);
    descramble_sma_p(&mut expected_p, SmaVariant::Kof99).unwrap();

    let s = vec![0_u8; 32];
    let m1 = vec![0_u8; 16];
    let va = vec![0_u8; 16];
    let c = vec![0_u8; 128];
    let p_pin = sha256_hex(&expected_p);

    let lines = [
        "R\tneogeo.kof99syn.r1\tkof99syn\t\t\trunnable\tstandard\t0\t251\t\tsma-p-kof99\tsma-kof99\t\tdraft"
            .to_owned(),
        format!("G\tP\t{SMA_P_BYTES}\t{p_pin}"),
        step("sma-chip.p1", &chip_data, "Copy:786432:262144"),
        step("sma-enc.p2", &enc_data, "Copy:1048576:8388608"),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &s, "Copy:0:32"),
        "G\tM1\t16\t".to_owned(),
        step("m1.m1", &m1, "Copy:0:16"),
        "G\tVA\t16\t".to_owned(),
        step("v1.v1", &va, "Copy:0:16"),
        "G\tC\t128\t".to_owned(),
        step("c1.c1", &c, "Copy:0:128"),
    ];

    let store = MemoryStore::new()
        .with("sma-chip.p1", &chip_data)
        .with("sma-enc.p2", &enc_data)
        .with("s1.s1", &s)
        .with("m1.m1", &m1)
        .with("v1.v1", &va)
        .with("c1.c1", &c);
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let collection = Collection::new("kof99syn.zip", &store);

    // Without offering the SMA device token, import fails with Unsupported::Device.
    let err = Importer::new(&catalogue)
        .import_set(None, &collection)
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::RecipeUnsupported {
            reason: Unsupported::Device(ref d),
            ..
        } if d == "sma-kof99"
    ));

    // With the device offered, sma-p-kof99 runs and satisfies the pinned normalized SHA-256.
    let imported = Importer::new(&catalogue)
        .with_devices(&["sma-kof99"])
        .import_set(None, &collection)
        .unwrap();
    assert_eq!(imported.via, Some(Via::SetName));
    assert_eq!(imported.cartridge.p(), expected_p.as_slice());
}

#[test]
fn importer_rejects_non_9mib_p_region_for_sma_p_transform() {
    let p_raw = vec![0xaa_u8; 0x10_0000];
    let s = vec![0_u8; 32];
    let m1 = vec![0_u8; 16];
    let va = vec![0_u8; 16];
    let c = vec![0_u8; 128];

    let lines = [
        "R\tneogeo.badsma.r1\tbadsma\t\t\trunnable\tstandard\t0\t253\t\tsma-p-garou\t\t\tdraft"
            .to_owned(),
        format!("G\tP\t{}\t", p_raw.len()),
        step("p1.p1", &p_raw, &format!("Copy:0:{}", p_raw.len())),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &s, "Copy:0:32"),
        "G\tM1\t16\t".to_owned(),
        step("m1.m1", &m1, "Copy:0:16"),
        "G\tVA\t16\t".to_owned(),
        step("v1.v1", &va, "Copy:0:16"),
        "G\tC\t128\t".to_owned(),
        step("c1.c1", &c, "Copy:0:128"),
    ];

    let store = MemoryStore::new()
        .with("p1.p1", &p_raw)
        .with("s1.s1", &s)
        .with("m1.m1", &m1)
        .with("v1.v1", &va)
        .with("c1.c1", &c);
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let err = Importer::new(&catalogue)
        .import_set(None, &Collection::new("badsma.zip", &store))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::SizeMismatch { expected, actual, .. }
            if expected == u64::try_from(SMA_P_BYTES).unwrap()
                && actual == u64::try_from(p_raw.len()).unwrap()
    ));
}
