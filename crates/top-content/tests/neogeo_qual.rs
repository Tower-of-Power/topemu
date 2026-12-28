// SPDX-License-Identifier: MPL-2.0
//! Per-revision Neo Geo cartridge qualification tests (I-NG-QUAL, #925).
//!
//! Non-ignored tests validate the committed qualification matrix
//! (`docs/process/neogeo-qual-matrix.tsv`), the catalogue status columns in
//! `crates/top-content/data/neogeo/recipes.tsv`, the synthetic device and
//! reset/restore vectors, the post-transform region hash comparator, the
//! evidence hash helper, and the machine-readable JSON output for F-NG-COMPAT
//! (#962) without touching private media.
//!
//! The ignored test runs the full pipeline against real sets supplied through
//! environment variables only:
//!
//! - `TOP_CORPUS_DIR` (or `TOP_NEOGEO_BIOS_DIR`): directory holding firmware.
//! - `TOP_NEOGEO_SETS_DIR`: directory holding standalone, split or merged sets.
//! - `TOP_NEOGEO_ORACLE_DIR`: optional directory holding `<set>.manifest` files
//!   produced by `tools/neogeo_oracle.py --eval-set`.
//! - `TOP_NEOGEO_BIOS_ZIP`: optional BIOS zip for split archives.
//! - `TOP_NEOGEO_SET`: optional single set name to evaluate.
//! - `TOP_NEOGEO_ORACLE_REV`: optional pinned oracle revision string.
//! - `TOP_NEOGEO_MAX_FIELDS`: optional field timeout override (default: 3,600).
//!
//! No ROM, BIOS or game bytes and no private corpus paths belong in this file.

use std::path::{Path, PathBuf};
use top_content::firmware::neogeo::Row;
use top_content::neogeo::qualify::{
    CheckResult, DEFAULT_MAX_FIELDS, FirmwarePool, OracleRegionHashes, QualEvalInput, QualRow,
    check_content_hashes, check_content_hashes_for_recipe, compute_evidence_sha256,
    evaluate_device_checks, evaluate_qual_row, hex_lower, load_cartridge_prepared_for_set,
    parse_qual_matrix, qual_rows_to_json, resolve_set_archive, sha256_bytes,
    source_rev_from_provenance,
};
use top_content::neogeo::recipe::{Chunk, Kind, PlanRegion, RegionPlan, Step};
use top_content::neogeo::{
    Cartridge as PreparedCartridge, PreparedImage, QualStatus, Recipe, Region, inventory, recipe,
};

fn repo_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn qual_matrix_text() -> String {
    std::fs::read_to_string(repo_file("docs/process/neogeo-qual-matrix.tsv"))
        .expect("read docs/process/neogeo-qual-matrix.tsv")
}

fn synthetic_recipe(set: &str, devices: &[&str], cart_ram: u32, ngh: Option<u32>) -> Recipe {
    Recipe {
        id: format!("neogeo.{set}.r1"),
        set: set.to_owned(),
        parent: None,
        bios: None,
        support: top_content::neogeo::Support::ListedOnly,
        board: "standard".to_owned(),
        cart_ram,
        ngh,
        alias_of: None,
        transforms: Vec::new(),
        devices: devices.iter().map(|s| (*s).to_owned()).collect(),
        notes: Vec::new(),
        provenance: "draft;mame-softlist@7713cf7196a5f412c206117ce2c0d01320e5379f".to_owned(),
        qual_status: QualStatus::IdentifiedByCatalogue,
        qual_evidence_sha256: None,
        regions: Vec::new(),
    }
}

fn synthetic_prepared(vb: Option<Vec<u8>>) -> PreparedCartridge {
    let mut image = PreparedImage::new("neogeo.synthetic.r1", 0).unwrap();
    image.set_region(Region::P, vec![0x11; 512]).unwrap();
    image.set_region(Region::S, vec![0x22; 64]).unwrap();
    image.set_region(Region::M1, vec![0x33; 128]).unwrap();
    image.set_region(Region::VA, vec![0x44; 64]).unwrap();
    if let Some(vb_bytes) = vb {
        image.set_region(Region::VB, vb_bytes).unwrap();
    }
    image.set_region(Region::C, vec![0x55; 256]).unwrap();
    PreparedCartridge::from_image(image).unwrap()
}

#[test]
fn qual_matrix_covers_every_recipe_row_and_matches_catalogue() {
    let text = qual_matrix_text();
    for line in text.lines() {
        assert!(
            !line.contains("/home/"),
            "no local path allowed in neogeo-qual-matrix.tsv: {line}"
        );
    }
    let rows = parse_qual_matrix(&text).expect("valid neogeo-qual-matrix.tsv");
    let cat = recipe::builtin().expect("builtin recipe catalogue");
    assert_eq!(rows.len(), cat.recipes().len());
    for (row, rec) in rows.iter().zip(cat.recipes().iter()) {
        assert_eq!(row.recipe_id, rec.id);
        assert_eq!(row.set, rec.set);
        assert_eq!(
            row.source_rev,
            source_rev_from_provenance(&rec.provenance).expect("pinned source_rev")
        );
        assert_eq!(row.status, rec.qual_status);
        match row.status {
            QualStatus::Supported => {
                assert_eq!(row.content_check, CheckResult::Pass);
                assert_eq!(row.boot_check, CheckResult::Pass);
                assert!(matches!(
                    row.device_check,
                    CheckResult::Pass | CheckResult::NotApplicable
                ));
                assert_ne!(row.oracle_rev, "-");
                assert_eq!(row.evidence_sha256.len(), 64);
                let evidence = rec
                    .qual_evidence_sha256
                    .as_ref()
                    .expect("supported recipe has an evidence hash");
                assert_eq!(hex_lower(evidence), row.evidence_sha256);
                assert_ne!(row.region_hashes, "-");
            }
            QualStatus::IdentifiedByCatalogue => {
                assert_eq!(row.content_check, CheckResult::Unrun);
                assert_eq!(row.boot_check, CheckResult::Unrun);
                assert_eq!(row.device_check, CheckResult::Unrun);
                assert_eq!(row.oracle_rev, "-");
                assert_eq!(row.evidence_sha256, "-");
                assert_eq!(row.region_hashes, "-");
                assert!(rec.qual_evidence_sha256.is_none());
            }
        }
    }
}

#[test]
fn qual_matrix_rejects_premature_supported_status() {
    let rev = "7713cf7196a5f412c206117ce2c0d01320e5379f";
    let ev = "ab".repeat(32);
    // Missing oracle_rev.
    let no_oracle = format!("neogeo.x.r1\tx\t{rev}\t-\tpass\tpass\tn/a\tsupported\t{ev}\t-\tok\n");
    assert!(parse_qual_matrix(&no_oracle).is_err());
    // Missing evidence hash.
    let no_ev =
        format!("neogeo.x.r1\tx\t{rev}\tmame:0.289\tpass\tpass\tn/a\tsupported\t-\t-\tok\n");
    assert!(parse_qual_matrix(&no_ev).is_err());
    // Boot check failed.
    let boot_fail =
        format!("neogeo.x.r1\tx\t{rev}\tmame:0.289\tpass\tfail\tn/a\tsupported\t{ev}\t-\tfail\n");
    assert!(parse_qual_matrix(&boot_fail).is_err());
    // Device check unrun.
    let dev_unrun =
        format!("neogeo.x.r1\tx\t{rev}\tmame:0.289\tpass\tpass\tunrun\tsupported\t{ev}\t-\tfail\n");
    assert!(parse_qual_matrix(&dev_unrun).is_err());
    // Valid supported line passes validation.
    let valid =
        format!("neogeo.x.r1\tx\t{rev}\tmame:0.289\tpass\tpass\tpass\tsupported\t{ev}\t-\tok\n");
    let parsed = parse_qual_matrix(&valid).unwrap();
    assert_eq!(parsed[0].status, QualStatus::Supported);
}

#[test]
fn synthetic_device_checks_cover_every_supported_device_token() {
    let tokens = [
        "pro-ct0",
        "kof98-overlay",
        "mslugx-serial",
        "pvc",
        "sma-kof99",
        "sma-garou",
        "sma-garouh",
        "sma-mslug3",
        "sma-mslug3a",
        "sma-kof2000",
        "cart-ram-8k",
        "vliner-io",
        "link",
    ];
    for token in tokens {
        let rec = synthetic_recipe("syn", &[token], 0, None);
        let report = evaluate_device_checks(&rec);
        assert_eq!(
            report.result,
            CheckResult::Pass,
            "{token}: {}",
            report.detail
        );
        assert!(report.digest.is_some(), "{token} missing digest");
    }

    let plain = synthetic_recipe("plain", &[], 0, None);
    let plain_report = evaluate_device_checks(&plain);
    assert_eq!(plain_report.result, CheckResult::NotApplicable);
    assert!(plain_report.digest.is_none());

    let unknown = synthetic_recipe("bad", &["unknown-chip"], 0, None);
    let unknown_report = evaluate_device_checks(&unknown);
    assert_eq!(unknown_report.result, CheckResult::Fail);
}

#[test]
fn content_check_matches_oracle_manifest_and_detects_mismatches() {
    let cart = synthetic_prepared(Some(vec![0x66; 32]));
    let mut manifest = String::from("oracle mame 0.289\n");
    for (region, bytes) in [
        (Region::P, cart.p()),
        (Region::S, cart.s()),
        (Region::M1, cart.m1()),
        (Region::VA, cart.va()),
        (Region::VB, cart.vb().unwrap()),
        (Region::C, cart.c()),
    ] {
        use std::fmt::Write as _;
        writeln!(
            manifest,
            "region syn {} tag=:cslot1:{} length={} width=8 order=little-endian sha256={}",
            region.name(),
            region.name().to_ascii_lowercase(),
            bytes.len(),
            hex_lower(&sha256_bytes(bytes))
        )
        .unwrap();
    }
    let oracle = OracleRegionHashes::parse(&manifest).expect("parse oracle manifest");
    assert_eq!(oracle.oracle_rev.as_deref(), Some("mame:0.289"));

    let (res, actual, detail) = check_content_hashes(&cart, &oracle);
    assert_eq!(res, CheckResult::Pass, "{detail}");
    assert_eq!(actual.len(), 6);

    // Flipping one oracle hash must fail the content check.
    let mut tampered = oracle;
    let mut bad = *tampered.regions.get(&Region::P).unwrap();
    bad[0] ^= 0x01;
    tampered.regions.insert(Region::P, bad);
    let (res, _, detail) = check_content_hashes(&cart, &tampered);
    assert_eq!(res, CheckResult::Fail);
    assert!(detail.contains("P:hash-mismatch"), "{detail}");

    // Removing a region present in the cartridge must fail as missing-in-oracle.
    let missing = OracleRegionHashes::default();
    let (res, _, detail) = check_content_hashes(&cart, &missing);
    assert_eq!(res, CheckResult::Fail);
    assert!(detail.contains("missing-in-oracle"), "{detail}");
}

#[test]
fn content_check_accepts_only_zero_padding_after_a_matching_prefix() {
    let cart = synthetic_prepared(None);
    let s = cart.s().to_vec();
    let manifest = format!(
        "region syn S length={} sha256={}",
        s.len(),
        hex_lower(&sha256_bytes(&s))
    );
    let mut oracle = OracleRegionHashes::parse(&manifest).expect("parse oracle manifest");
    oracle.regions.extend(
        [
            (Region::P, cart.p()),
            (Region::M1, cart.m1()),
            (Region::VA, cart.va()),
            (Region::C, cart.c()),
        ]
        .map(|(region, bytes)| (region, sha256_bytes(bytes))),
    );

    let mut image = cart.into_image();
    let mut padded_s = s;
    padded_s.resize(padded_s.len() * 2, 0);
    image.set_region(Region::S, padded_s.clone()).unwrap();
    let cart = PreparedCartridge::from_image(image).unwrap();
    let (result, _, detail) = check_content_hashes(&cart, &oracle);
    assert_eq!(result, CheckResult::Pass, "{detail}");

    *padded_s.last_mut().unwrap() = 1;
    let mut image = cart.into_image();
    image.set_region(Region::S, padded_s).unwrap();
    let cart = PreparedCartridge::from_image(image).unwrap();
    let (result, _, detail) = check_content_hashes(&cart, &oracle);
    assert_eq!(result, CheckResult::Fail);
    assert!(detail.contains("S:hash-mismatch"), "{detail}");
}

#[test]
fn content_check_accepts_declared_tail_fill_only_when_exact() {
    let prefix = [0x11; 128];
    let mut padded_p = prefix.to_vec();
    padded_p.resize(256, 0xff);
    let mut image = synthetic_prepared(None).into_image();
    image.set_region(Region::P, padded_p.clone()).unwrap();
    let cart = PreparedCartridge::from_image(image).unwrap();

    let manifest = format!(
        "region syn P length=128 sha256={}",
        hex_lower(&sha256_bytes(&prefix))
    );
    let mut oracle = OracleRegionHashes::parse(&manifest).expect("parse oracle manifest");
    oracle.regions.extend(
        [
            (Region::S, cart.s()),
            (Region::M1, cart.m1()),
            (Region::VA, cart.va()),
            (Region::C, cart.c()),
        ]
        .map(|(region, bytes)| (region, sha256_bytes(bytes))),
    );
    let (result, _, detail) = check_content_hashes(&cart, &oracle);
    assert_eq!(result, CheckResult::Fail);
    assert_eq!(detail, "content_mismatch=P:hash-mismatch");

    let tail_fill = |value| Chunk::Fill {
        offset: 128,
        len: 128,
        value,
    };
    let member = Step {
        name: "synthetic-p".to_owned(),
        size: 128,
        crc32: None,
        sha1: Some([0; 20]),
        bad_dump: false,
        no_dump: false,
        chunks: vec![Chunk::Load {
            kind: Kind::WordSwap,
            offset: 0,
            len: 128,
        }],
    };
    let mut recipe = synthetic_recipe("synthetic", &[], 0, None);
    recipe.regions.push(RegionPlan {
        region: PlanRegion::Cart(Region::P),
        declared: 256,
        norm_sha256: None,
        steps: vec![
            member.clone(),
            Step {
                name: String::new(),
                size: 128,
                crc32: None,
                sha1: None,
                bad_dump: false,
                no_dump: false,
                chunks: vec![tail_fill(0xff)],
            },
        ],
    });
    let (result, _, detail) = check_content_hashes_for_recipe(&cart, Some(&recipe), &oracle);
    assert_eq!(result, CheckResult::Pass, "{detail}");

    let assert_mismatch = |cart: &PreparedCartridge, recipe: &Recipe| {
        let (result, _, detail) = check_content_hashes_for_recipe(cart, Some(recipe), &oracle);
        assert_eq!(result, CheckResult::Fail);
        assert_eq!(detail, "content_mismatch=P:hash-mismatch");
    };
    let mut zero_tail_p = prefix.to_vec();
    zero_tail_p.resize(256, 0x00);
    let mut image = cart.clone().into_image();
    image.set_region(Region::P, zero_tail_p).unwrap();
    let zero_tail_cart = PreparedCartridge::from_image(image).unwrap();
    assert_mismatch(&zero_tail_cart, &recipe);

    padded_p[128] = 0xfe;
    let mut image = cart.clone().into_image();
    image.set_region(Region::P, padded_p).unwrap();
    let altered_cart = PreparedCartridge::from_image(image).unwrap();
    assert_mismatch(&altered_cart, &recipe);

    let mut wrong_fill_recipe = recipe.clone();
    wrong_fill_recipe.regions[0].steps[1].chunks[0] = tail_fill(0xaa);
    assert_mismatch(&cart, &wrong_fill_recipe);

    recipe.regions[0].steps.push(Step {
        name: "synthetic-overwrite".to_owned(),
        size: 2,
        chunks: vec![Chunk::Load {
            kind: Kind::WordSwap,
            offset: 128,
            len: 2,
        }],
        ..member
    });
    assert_mismatch(&cart, &recipe);
}

#[test]
fn oracle_manifest_rejects_malformed_region_lengths() {
    let err = OracleRegionHashes::parse("region syn S length=invalid").unwrap_err();
    assert!(err.contains("bad length"), "{err}");
}

#[test]
fn evidence_hash_and_json_summary_are_deterministic_and_machine_readable() {
    let rec = synthetic_recipe("kof98", &["kof98-overlay"], 0, None);
    let mut row = QualRow::unrun(&rec, "7713cf7196a5f412c206117ce2c0d01320e5379f");
    let h1 = compute_evidence_sha256(&row, Some(1), Some(2), Some("abc"));
    let h2 = compute_evidence_sha256(&row, Some(1), Some(2), Some("abc"));
    assert_eq!(h1, h2);
    row.oracle_rev = "mame:0.289".to_owned();
    let h3 = compute_evidence_sha256(&row, Some(1), Some(2), Some("abc"));
    assert_ne!(h1, h3);

    let json = qual_rows_to_json(&[row]).expect("serialize qual rows JSON");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    let arr = parsed.as_array().expect("JSON array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["recipe_id"], "neogeo.kof98.r1");
    assert_eq!(arr[0]["status"], "identified-by-catalogue");
    assert_eq!(arr[0]["oracle_rev"], "mame:0.289");
}

#[test]
#[ignore = "I-NG-QUAL: requires TOP_CORPUS_DIR, TOP_NEOGEO_SETS_DIR, and optional TOP_NEOGEO_ORACLE_DIR"]
fn qualify_catalogue_rows_from_corpus() {
    let bios_dir = PathBuf::from(
        std::env::var_os("TOP_NEOGEO_BIOS_DIR")
            .or_else(|| std::env::var_os("TOP_CORPUS_DIR"))
            .expect("set TOP_CORPUS_DIR or TOP_NEOGEO_BIOS_DIR"),
    );
    let sets_dir =
        PathBuf::from(std::env::var_os("TOP_NEOGEO_SETS_DIR").expect("set TOP_NEOGEO_SETS_DIR"));
    let oracle_dir = std::env::var_os("TOP_NEOGEO_ORACLE_DIR").map(PathBuf::from);
    let bios_zip = std::env::var_os("TOP_NEOGEO_BIOS_ZIP").map(PathBuf::from);
    let filter_set = std::env::var("TOP_NEOGEO_SET")
        .ok()
        .map(|s| s.to_ascii_lowercase());
    let oracle_rev = std::env::var("TOP_NEOGEO_ORACLE_REV").ok();
    let max_fields = std::env::var("TOP_NEOGEO_MAX_FIELDS").map_or(DEFAULT_MAX_FIELDS, |raw| {
        raw.parse::<u64>()
            .expect("TOP_NEOGEO_MAX_FIELDS must be a positive integer")
    });

    let pool = FirmwarePool::scan(&bios_dir).expect("scan firmware pool");
    let catalogue = recipe::builtin().expect("builtin catalogue");
    let inv = inventory::builtin().ok();
    let matrix = parse_qual_matrix(&qual_matrix_text()).expect("valid neogeo-qual-matrix.tsv");
    let mut failures = Vec::new();

    for entry in &matrix {
        if let Some(target) = &filter_set
            && entry.set != *target
        {
            continue;
        }
        let rec = catalogue
            .recipe(&entry.recipe_id)
            .expect("matrix recipe_id exists in catalogue");
        let Some((cart_path, parent_zip)) = resolve_set_archive(&sets_dir, rec) else {
            eprintln!(
                "SKIP  {} (archive absent from TOP_NEOGEO_SETS_DIR)",
                entry.recipe_id
            );
            continue;
        };
        let cart = match load_cartridge_prepared_for_set(
            &cart_path,
            Some(&entry.set),
            parent_zip.as_deref(),
            catalogue,
            inv,
            bios_zip.as_deref(),
        ) {
            Ok(cart) => cart,
            Err(err)
                if entry.status != QualStatus::Supported
                    && filter_set.is_none()
                    && cart_path.file_stem() != Some(entry.set.as_ref()) =>
            {
                // A parent ZIP need not contain every unqualified clone.
                eprintln!("SKIP  {} ({err})", entry.recipe_id);
                continue;
            }
            Err(err) => panic!("{}: {err}", entry.recipe_id),
        };
        let oracle = oracle_dir
            .as_ref()
            .map(|dir| dir.join(format!("{}.manifest", entry.set)))
            .filter(|p| p.is_file())
            .map(|path| {
                let text = std::fs::read_to_string(&path).expect("read oracle manifest");
                OracleRegionHashes::parse(&text).expect("parse oracle manifest")
            });
        let report = evaluate_qual_row(QualEvalInput {
            recipe: rec,
            source_rev: &entry.source_rev,
            oracle: oracle.as_ref(),
            oracle_rev_override: oracle_rev.as_deref(),
            cart: Some(cart),
            firmware_pool: Some(&pool),
            board_row: Row::Mvs,
            max_fields,
        })
        .expect("evaluate catalogue row");
        eprintln!("{}", report.to_tsv_line());
        if entry.status == QualStatus::Supported
            && (report.status != QualStatus::Supported
                || (entry.evidence_sha256 != "-"
                    && report.evidence_sha256 != entry.evidence_sha256))
        {
            failures.push(format!(
                "{}: regression (want supported/{} got {}/{})",
                entry.recipe_id,
                entry.evidence_sha256,
                report.status.key(),
                report.evidence_sha256
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "qualification regressions:\n{}",
        failures.join("\n")
    );
}
