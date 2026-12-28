// SPDX-License-Identifier: MPL-2.0
//! Corpus-gated stock firmware qualification tests (I-NG-BOOT1, #886).
//!
//! Non-ignored tests validate the committed matrix (`docs/process/neogeo-boot-matrix.tsv`)
//! and qualification table (`docs/process/NEOGEO-QUALIFICATION.md`) against
//! CORPUS0 (`top_content::firmware::neogeo::CATALOG`) without touching private
//! media.
//!
//! Ignored tests exercise each of the five qualification gates against real
//! firmware supplied via `TOP_CORPUS_DIR` (or `TOP_NEOGEO_BIOS_DIR`):
//!
//! - `TOP_CORPUS_DIR`: directory holding firmware files or archives
//!   (`neogeo.zip`, `aes.zip`, `irrmaze.zip`, or loose files).
//! - `TOP_NEOGEO_BIOS_DIR`: optional override for firmware directory.
//! - `TOP_NEOGEO_CART`: optional path to an unprotected cartridge (prepared
//!   image, `.neo`, or `.zip`) for `aes-cart-title` and `mvs-game-boot`.
//! - `TOP_NEOGEO_BIOS_SHA1`: optional lower-case SHA-1 to test one specific
//!   CORPUS0 BIOS row in the single-gate tests.
//! - `TOP_NEOGEO_MAX_FIELDS`: optional field bound override (default: 3,600).
//!
//! No BIOS, ROM or cartridge bytes and no private paths belong in this file.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use top_content::firmware::neogeo::{CATALOG, Class, Role, Row};
use top_content::neogeo::qualify::{
    DEFAULT_MAX_FIELDS, FirmwarePool, Gate, Status, format_row_variant, load_cartridge,
    parse_matrix, run_gate, run_gate_variant,
};
use top_content::neogeo::{inventory, recipe};
use top_core::neogeo::BoardVariant;

fn repo_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn matrix_text() -> String {
    std::fs::read_to_string(repo_file("docs/process/neogeo-boot-matrix.tsv"))
        .expect("read docs/process/neogeo-boot-matrix.tsv")
}

fn corpus_bios_dir() -> PathBuf {
    let raw = std::env::var_os("TOP_NEOGEO_BIOS_DIR")
        .or_else(|| std::env::var_os("TOP_CORPUS_DIR"))
        .expect("set TOP_CORPUS_DIR (or TOP_NEOGEO_BIOS_DIR) to run I-NG-BOOT1 qualification");
    let path = PathBuf::from(raw);
    assert!(
        path.exists(),
        "firmware directory does not exist: {}",
        path.display()
    );
    path
}

fn max_fields() -> u64 {
    std::env::var("TOP_NEOGEO_MAX_FIELDS").map_or(DEFAULT_MAX_FIELDS, |raw| {
        raw.parse::<u64>()
            .expect("TOP_NEOGEO_MAX_FIELDS must be a positive integer")
    })
}

fn load_pool_and_bios(row: Row) -> (FirmwarePool, top_content::firmware::neogeo::Resolved) {
    let pool = FirmwarePool::scan(&corpus_bios_dir()).expect("scan firmware pool");
    assert!(!pool.is_empty(), "no catalogued Neo Geo firmware found");
    let resolved = if let Ok(sha1) = std::env::var("TOP_NEOGEO_BIOS_SHA1") {
        pool.resolve_by_bios_sha1(row, &sha1.to_ascii_lowercase())
            .expect("resolve requested BIOS SHA-1")
    } else {
        pool.resolve_default(row)
            .expect("resolve default stock BIOS for row")
    };
    (pool, resolved)
}

fn load_optional_cart() -> Option<(top_core::neogeo::Cartridge, [u8; 32])> {
    let path = PathBuf::from(std::env::var_os("TOP_NEOGEO_CART")?);
    let catalogue = recipe::builtin().expect("builtin recipe catalogue");
    let inv = inventory::builtin().ok();
    let bios_zip = std::env::var_os("TOP_NEOGEO_BIOS_ZIP").map(PathBuf::from);
    Some(
        load_cartridge(&path, catalogue, inv, bios_zip.as_deref())
            .expect("load unprotected cartridge from TOP_NEOGEO_CART"),
    )
}

#[test]
fn boot_matrix_covers_every_corpus0_bios_row() {
    let text = matrix_text();
    for line in text.lines() {
        assert!(
            !line.contains("/home/"),
            "no local path allowed in matrix TSV: {line}"
        );
    }
    let rows = parse_matrix(&text).expect("valid neogeo-boot-matrix.tsv");
    let mut seen_bios = BTreeSet::new();
    let mut seen_pairs: HashSet<(Gate, Row, &'static str)> = HashSet::new();
    let mut seen_variant_pairs: HashSet<(Gate, Row, BoardVariant, &'static str)> = HashSet::new();
    for row in &rows {
        let entry = CATALOG
            .iter()
            .find(|e| e.role == Role::Bios && e.sha1 == row.bios_sha1)
            .unwrap_or_else(|| panic!("matrix BIOS SHA-1 not in CATALOG: {}", row.bios_sha1));
        seen_bios.insert(entry.sha1);
        match (row.row, entry.class) {
            (None, Class::Unadopted) => {
                assert_eq!(row.status, Status::Unadopted, "{}", entry.name);
            }
            (Some(board_row), _) => {
                assert!(
                    entry.accepted_by(board_row),
                    "{} is not accepted by {}",
                    entry.name,
                    board_row.name()
                );
                if let Some(variant) = row.variant {
                    assert!(
                        seen_variant_pairs.insert((row.gate, board_row, variant, entry.sha1)),
                        "duplicate variant matrix row for {} {}:{} {}",
                        row.gate.key(),
                        board_row.name(),
                        variant.key(),
                        entry.sha1
                    );
                } else {
                    assert!(
                        seen_pairs.insert((row.gate, board_row, entry.sha1)),
                        "duplicate matrix row for {} {} {}",
                        row.gate.key(),
                        board_row.name(),
                        entry.sha1
                    );
                }
            }
            (None, _) => panic!("adopted entry {} has row '-'", entry.name),
        }
    }
    for entry in CATALOG.iter().filter(|e| e.role == Role::Bios) {
        assert!(
            seen_bios.contains(entry.sha1),
            "CORPUS0 BIOS {} ({}) missing from neogeo-boot-matrix.tsv",
            entry.name,
            entry.sha1
        );
        for board_row in entry.rows() {
            let expected_gates: &[Gate] = match board_row {
                Row::Mvs | Row::MvsGame => &[
                    Gate::MvsEmptyCrosshatch,
                    Gate::MvsServiceMenu,
                    Gate::MvsGameBoot,
                ],
                Row::Aes => &[Gate::AesEmpty, Gate::AesCartTitle],
                Row::AesDev => &[Gate::AesEmpty],
            };
            for &gate in expected_gates {
                assert!(
                    seen_pairs.contains(&(gate, board_row, entry.sha1)),
                    "missing matrix row for {} {} {} ({})",
                    gate.key(),
                    board_row.name(),
                    entry.name,
                    entry.sha1
                );
            }
        }
    }
    assert_eq!(
        rows.len(),
        159,
        "expected 127 CORPUS0 rows + 32 I-NG-VARIANTS rows"
    );
}

#[test]
fn boot_matrix_pins_the_digests_required_by_each_gate() {
    for row in parse_matrix(&matrix_text()).unwrap() {
        let pinned = row.status == Status::Qualified;
        for (digest, required, width) in [
            (&row.cart_sha256, pinned && row.gate.needs_cartridge(), 64),
            (&row.video_digest, pinned, 16),
            (&row.audio_digest, pinned, 16),
            (
                &row.backup_sha256,
                pinned && row.gate == Gate::MvsServiceMenu,
                64,
            ),
        ] {
            if required {
                assert_eq!(digest.len(), width, "{row:?}");
                assert!(
                    digest
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                    "{row:?}"
                );
            } else {
                assert_eq!(digest, "-", "{row:?}");
            }
        }
    }
}

#[test]
fn boot_matrix_covers_every_board_variant() {
    let rows = parse_matrix(&matrix_text()).expect("valid neogeo-boot-matrix.tsv");
    let doc = std::fs::read_to_string(repo_file("docs/process/NEOGEO-QUALIFICATION.md"))
        .expect("read docs/process/NEOGEO-QUALIFICATION.md");
    for variant in BoardVariant::ALL {
        assert!(
            doc.contains(variant.key()),
            "variant {} missing from NEOGEO-QUALIFICATION.md",
            variant.key()
        );
        if variant == BoardVariant::Aes {
            // Base AES is covered by the unvarianted `aes` rows.
            assert!(
                rows.iter()
                    .any(|r| r.row == Some(Row::Aes) && r.variant.is_none())
            );
            continue;
        }
        let matching: Vec<_> = rows.iter().filter(|r| r.variant == Some(variant)).collect();
        assert!(
            !matching.is_empty(),
            "variant {} missing from neogeo-boot-matrix.tsv",
            variant.key()
        );
        if !variant.is_available() {
            for r in matching {
                assert_eq!(r.status, Status::Unqualified);
                assert!(
                    r.detail.starts_with("TODO:unavailable:"),
                    "unavailable variant {} row missing TODO:unavailable: marker: {}",
                    variant.key(),
                    r.detail
                );
            }
        }
    }
}

#[test]
fn boot_matrix_covers_all_five_gates() {
    let rows = parse_matrix(&matrix_text()).expect("valid neogeo-boot-matrix.tsv");
    let gates: BTreeSet<Gate> = rows.iter().map(|r| r.gate).collect();
    for gate in Gate::ALL {
        assert!(
            gates.contains(&gate),
            "gate {} missing from neogeo-boot-matrix.tsv",
            gate.key()
        );
    }
}

#[test]
fn qualification_doc_lists_every_corpus0_bios_without_private_paths() {
    let doc = std::fs::read_to_string(repo_file("docs/process/NEOGEO-QUALIFICATION.md"))
        .expect("read docs/process/NEOGEO-QUALIFICATION.md");
    assert!(
        !doc.contains("/home/"),
        "no local path allowed in NEOGEO-QUALIFICATION.md"
    );
    for entry in CATALOG.iter().filter(|e| e.role == Role::Bios) {
        assert!(
            doc.contains(entry.sha1),
            "CORPUS0 BIOS {} ({}) missing from NEOGEO-QUALIFICATION.md",
            entry.name,
            entry.sha1
        );
    }
}

#[test]
#[ignore = "I-NG-BOOT1: requires TOP_CORPUS_DIR with stock AES firmware"]
fn aes_empty_slot_reaches_stable_video() {
    let (_pool, resolved) = load_pool_and_bios(Row::Aes);
    let report = run_gate(Gate::AesEmpty, Row::Aes, &resolved, None, max_fields())
        .expect("run aes-empty gate");
    eprintln!("{}", report.to_tsv_line());
    assert!(report.qualified, "aes-empty unqualified: {}", report.detail);
}

#[test]
#[ignore = "I-NG-BOOT1: requires TOP_CORPUS_DIR and TOP_NEOGEO_CART with AES firmware and unprotected cartridge"]
fn aes_unprotected_cart_reaches_title() {
    let (_pool, resolved) = load_pool_and_bios(Row::Aes);
    let cart = load_optional_cart().expect("set TOP_NEOGEO_CART for aes-cart-title gate");
    let report = run_gate(
        Gate::AesCartTitle,
        Row::Aes,
        &resolved,
        Some(cart),
        max_fields(),
    )
    .expect("run aes-cart-title gate");
    eprintln!("{}", report.to_tsv_line());
    assert!(
        report.qualified,
        "aes-cart-title unqualified: {}",
        report.detail
    );
}

#[test]
#[ignore = "I-NG-BOOT1: requires TOP_CORPUS_DIR with stock MVS firmware"]
fn mvs_empty_slot_reaches_crosshatch() {
    let (_pool, resolved) = load_pool_and_bios(Row::Mvs);
    let report = run_gate(
        Gate::MvsEmptyCrosshatch,
        Row::Mvs,
        &resolved,
        None,
        max_fields(),
    )
    .expect("run mvs-empty-crosshatch gate");
    eprintln!("{}", report.to_tsv_line());
    assert!(
        report.qualified,
        "mvs-empty-crosshatch unqualified: {}",
        report.detail
    );
}

#[test]
#[ignore = "I-NG-BOOT1: requires TOP_CORPUS_DIR with stock MVS firmware"]
fn mvs_service_menu_reads_and_writes_settings() {
    let (_pool, resolved) = load_pool_and_bios(Row::Mvs);
    let report = run_gate(
        Gate::MvsServiceMenu,
        Row::Mvs,
        &resolved,
        None,
        max_fields(),
    )
    .expect("run mvs-service-menu gate");
    eprintln!("{}", report.to_tsv_line());
    assert!(
        report.qualified,
        "mvs-service-menu unqualified: {}",
        report.detail
    );
}

#[test]
#[ignore = "I-NG-BOOT1: requires TOP_CORPUS_DIR and TOP_NEOGEO_CART with MVS firmware and unprotected cartridge"]
fn mvs_unprotected_game_boots() {
    let (_pool, resolved) = load_pool_and_bios(Row::Mvs);
    let cart = load_optional_cart().expect("set TOP_NEOGEO_CART for mvs-game-boot gate");
    let report = run_gate(
        Gate::MvsGameBoot,
        Row::Mvs,
        &resolved,
        Some(cart),
        max_fields(),
    )
    .expect("run mvs-game-boot gate");
    eprintln!("{}", report.to_tsv_line());
    assert!(
        report.qualified,
        "mvs-game-boot unqualified: {}",
        report.detail
    );
}

#[test]
#[ignore = "I-NG-BOOT1: requires TOP_CORPUS_DIR with CORPUS0 firmware rows"]
fn corpus0_firmware_rows_qualify_individually() {
    let pool = FirmwarePool::scan(&corpus_bios_dir()).expect("scan firmware pool");
    let cart = load_optional_cart();
    let rows = parse_matrix(&matrix_text()).expect("valid neogeo-boot-matrix.tsv");
    let mut failed = Vec::new();
    for entry in &rows {
        let Some(board_row) = entry.row else {
            eprintln!(
                "SKIP  {} - {} (unadopted)",
                entry.gate.key(),
                entry.bios_sha1
            );
            continue;
        };
        let row = format_row_variant(board_row, entry.variant);
        if let Some(variant) = entry.variant
            && let Some(reason) = variant.unavailable_reason()
        {
            eprintln!(
                "SKIP  {} {row} {} (unavailable: {reason})",
                entry.gate.key(),
                entry.bios_sha1
            );
            continue;
        }
        if entry.status != Status::Qualified {
            eprintln!(
                "SKIP  {} {row} {} (unqualified)",
                entry.gate.key(),
                entry.bios_sha1
            );
            continue;
        }
        if !pool.contains(&entry.bios_sha1) {
            eprintln!(
                "SKIP  {} {row} {} (BIOS absent from corpus)",
                entry.gate.key(),
                entry.bios_sha1
            );
            continue;
        }
        if entry.gate.needs_cartridge() && cart.is_none() {
            eprintln!(
                "SKIP  {} {row} {} (TOP_NEOGEO_CART not set)",
                entry.gate.key(),
                entry.bios_sha1
            );
            continue;
        }
        let resolved = pool
            .resolve_by_bios_sha1(board_row, &entry.bios_sha1)
            .expect("resolve BIOS row");
        let cart_arg = if entry.gate.needs_cartridge() {
            cart.clone()
        } else {
            None
        };
        let report = run_gate_variant(
            entry.gate,
            board_row,
            entry.variant,
            &resolved,
            cart_arg,
            entry.fields,
        )
        .expect("execute qualification gate");
        let line = report.to_tsv_line();
        eprintln!("{line}");
        let mut actual = parse_matrix(&line).expect("valid gate report").remove(0);
        // As in the matrix runner, compare all columns except diagnostic text.
        actual.detail.clone_from(&entry.detail);
        if &actual != entry {
            failed.push(format!("expected {entry:?}, got {line}"));
        }
    }
    assert!(
        failed.is_empty(),
        "qualification failures:\n{}",
        failed.join("\n")
    );
}
