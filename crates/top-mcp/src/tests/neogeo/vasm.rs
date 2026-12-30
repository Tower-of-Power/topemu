// SPDX-License-Identifier: MPL-2.0
//! Synthetic normalized stores and superseded CD installations through MCP.

use std::{fs, io::ErrorKind, path::Path, process::Command};

use serde_json::{Value, json};
use top_probe::layout::{Digests, crc32_hex, sha256_hex};

use super::{
    NeoBoard, Server, call, load_names, logs_server, open_cart, overlays_at, synthetic_cartridge,
    synthetic_cartridge_session,
};

const MAIN: &str = "vasmm68k_mot";
const SOUND: &str = "vasmz80_std";

// Reconstruct every statement these fixtures may emit, even on CI without
// vasm. A second origin, implicit alignment or a stray statement is a failure.
fn reconstruct(source: &str, dialect: &str) -> Vec<u8> {
    let header = if dialect == MAIN {
        "    org 0\n"
    } else {
        "    .org 0\n    .macro db values:vararg\n    .byte \\values\n    .endm\n"
    };
    assert!(source.chars().all(|c| !c.is_control() || c == '\n'));
    let mut bytes = Vec::new();
    for line in source.strip_prefix(header).unwrap().lines() {
        let line = line.split(';').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(label) = line.strip_suffix(':') {
            assert!(label.starts_with(&format!("L{:08X}_", bytes.len())));
            assert!(
                label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            );
            continue;
        }
        match (dialect, line) {
            (MAIN, "rts") => bytes.extend([0x4e, 0x75]),
            (SOUND, "halt") => bytes.push(0x76),
            _ => {
                let (directive, prefix) = if dialect == MAIN {
                    ("dc.b ", "$")
                } else {
                    ("db ", "0x")
                };
                for field in line.strip_prefix(directive).unwrap().split(',') {
                    let digits = field.strip_prefix(prefix).unwrap();
                    assert_eq!(digits.len(), 2);
                    bytes.push(u8::from_str_radix(digits, 16).unwrap());
                }
            }
        }
    }
    bytes
}

fn assemble(dir: &Path, dialect: &str, expected: &[u8]) {
    let mut command = Command::new(dialect);
    if dialect == MAIN {
        command.arg("-m68000");
    }
    match command
        .current_dir(dir)
        .args(["-Fbin", "-o", "unit.bin", "unit.s"])
        .output()
    {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("Skipping external round trip: {dialect} is absent from PATH");
        }
        Err(error) => panic!("{error}"),
        Ok(output) => {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let binary = fs::read(dir.join("unit.bin")).unwrap();
            assert!(binary == expected, "{dialect} changed the unit");
        }
    }
}

fn export(server: &mut Server, filter: &Value, dialect: &str, bytes: &[u8]) -> (String, Value) {
    let manifest = call(
        server,
        "disasm.export",
        json!({
            "version":2, "format":"layout", "filter":filter,
        }),
    )
    .unwrap();
    let digests = Digests::compute(bytes);
    assert_eq!(manifest["digests"]["sha256"], sha256_hex(&digests.sha256));
    assert_eq!(manifest["digests"]["crc32"], crc32_hex(digests.crc32));
    assert_eq!(manifest["store"]["byte_len"], bytes.len().to_string());
    let mut args =
        json!({"version":2, "format":"vasm", "dialect":dialect, "filter":filter, "limit":2});
    let dir = std::env::temp_dir().join(format!(
        "topemu-neo-{}-{}",
        filter["store"],
        std::process::id()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("unit.s");
    args["path"] = json!(path);
    let page = call(server, "disasm.export", args.clone()).unwrap();
    args.as_object_mut().unwrap().remove("path");
    assert_eq!(page, call(server, "disasm.export", args).unwrap());
    assert_eq!(page["schema"], "topemu.vasm/1");
    for key in ["store", "totals", "digests"] {
        assert_eq!(page[key], manifest[key]);
    }
    let source = fs::read_to_string(path).unwrap();
    assert!(source.starts_with(page["source"].as_str().unwrap()));
    assert!(
        reconstruct(&source, dialect) == bytes,
        "source changed the unit"
    );
    assemble(&dir, dialect, bytes);
    fs::remove_dir_all(dir).unwrap();
    (source, manifest)
}

#[test]
fn normalized_rom_units_keep_banks_and_offsets_without_mirror_fill() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "symbols"));
    call(&mut server, "cdl.start", json!({})).unwrap();
    load_names(
        &mut server,
        "m68k",
        "0:200000",
        "P:100000 First\n0:200002 Return",
    );
    call(&mut server, "run.step", json!({"cpu":"m68k","count":100})).unwrap();
    load_names(&mut server, "m68k", "1:200000", "P:200000 Second");
    load_names(&mut server, "z80", "6:8000", "M1:18000 Driver.$entry");
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let cart = synthetic_cartridge(NeoBoard::Aes, "symbols");
    let (main, _) = export(&mut server, &json!({"store":256}), MAIN, &cart.p);
    for (offset, name) in [
        ("00100000", "First"),
        ("00100002", "Return"),
        ("00200000", "Second"),
    ] {
        assert!(
            main.lines()
                .any(|line| line.starts_with(&format!("L{offset}_"))
                    && line.ends_with(&format!("_{name}:")))
        );
    }
    assert!(main.contains("_P_BANK_0_200000:"));
    assert!(main.contains("_P_BANK_1_200000:"));
    assert!(main.contains("dc.b $70,$01"));
    assert!(main.contains("dc.b $70,$02"));
    assert!(main.contains("    rts\n"));
    assert!(main.contains("; P_BANK_SELECT"));
    assert!(!main.contains("Driver"));
    let (sound, _) = export(&mut server, &json!({"store":257}), SOUND, &cart.m1);
    assert!(sound.contains("_M1_BANK_6_008000:"));
    assert!(sound.contains("_NMI:"));
    assert!(sound.contains("_Driver__entry:"));
    assert!(sound.contains("; BANK_8000"));
    assert!(sound.contains("db 0x3E,0x20"));
    assert!(!sound.contains("First"));
}

#[test]
fn cd_units_keep_the_original_bytes_and_only_the_selected_generation_names() {
    let mut server = logs_server("ngcd-overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":80})).unwrap();
    let mut units = Vec::new();
    for (store, cpu, pc, scope, dialect, old, new) in [
        (
            2,
            "m68k",
            0x400,
            "PRG:400",
            MAIN,
            &[0x70, 1][..],
            &[0x70, 2][..],
        ),
        (8, "z80", 0, "Z80RAM:0", SOUND, &[0x3c][..], &[0x3d][..]),
    ] {
        let history = call(
            &mut server,
            "ngcd.overlays",
            json!({"store":store,"limit":64}),
        )
        .unwrap();
        let images = overlays_at(&history, pc);
        assert_eq!(images.len(), 2);
        for (image, name, bytes) in [
            (images[0], "Original", old),
            (images[1], "Replacement", new),
        ] {
            call(
                &mut server,
                "symbols.load",
                json!({
                    "cpu":cpu, "scope":scope, "format":"map", "input":format!("{scope} {name}"),
                    "segment":image["segment"], "generation":image["generation"],
                }),
            )
            .unwrap();
            units.push((image.clone(), dialect, bytes, name));
        }
    }
    call(&mut server, "cdl.stop", json!({})).unwrap();
    for (image, dialect, bytes, name) in units {
        let filter = json!({"store":image["store"], "generation":image["generation"]});
        let (source, manifest) = export(&mut server, &filter, dialect, bytes);
        assert_eq!(manifest["digests"]["sha256"], image["sha256"]);
        assert_eq!(manifest["store"]["generation"], image["generation"]);
        assert_eq!(manifest["spans"][0]["start"], "0");
        assert_eq!(manifest["spans"][0]["logical_start"], image["start"]);
        assert!(source.contains(&format!("_G{}_", image["generation"].as_str().unwrap())));
        assert_eq!(source.contains("_Original:"), name == "Original");
        assert_eq!(source.contains("_Replacement:"), name == "Replacement");
        if name == "Replacement" {
            assert_eq!(manifest["spans"][0]["kind"], "raw_fallback");
            assert!(source.contains(if dialect == MAIN {
                "dc.b $70,$02"
            } else {
                "db 0x3D"
            }));
        }
    }
    for filter in [
        json!({"store":2}),
        json!({"store":8,"generation":"999999"}),
        json!({}),
    ] {
        assert!(
            call(
                &mut server,
                "disasm.export",
                json!({"version":2, "format":"vasm", "dialect":MAIN, "filter":filter})
            )
            .is_err()
        );
    }
}

#[test]
fn dense_cd_labels_split_data_and_raw_spans_without_rebasing() {
    use std::fmt::Write as _;

    let mut server = logs_server("ngcd-dense");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":20})).unwrap();
    let history = call(&mut server, "ngcd.overlays", json!({"store":2})).unwrap();
    let image = overlays_at(&history, 0x400)[0];
    let mut input = String::new();
    for i in 0..300 {
        writeln!(input, "PRG:{:X} Label_{i}", 0x400 + i).unwrap();
    }
    let loaded = call(
        &mut server,
        "symbols.load",
        json!({
            "cpu":"m68k", "scope":"PRG:400", "format":"map", "input":input,
            "segment":image["segment"], "generation":image["generation"],
        }),
    )
    .unwrap();
    assert_eq!(loaded["loaded"], 300);
    call(&mut server, "cdl.stop", json!({})).unwrap();

    // Filtering to the CPU excludes the DMA claims but keeps the same names.
    let mut filter = json!({"store":2, "generation":image["generation"]});
    for kind in ["data", "raw_fallback"] {
        let manifest = call(
            &mut server,
            "disasm.export",
            json!({"version":2, "format":"layout", "filter":filter}),
        )
        .unwrap();
        let spans = manifest["spans"].as_array().unwrap();
        assert_eq!(spans.len(), 2);
        // The generation label shares the first byte with Label_0.
        assert_eq!(manifest["totals"]["label_count"], "301");
        assert_eq!(spans[1]["start"], "255");
        for span in spans {
            let start = span["start"].as_str().unwrap().parse::<u64>().unwrap();
            assert_eq!(span["kind"], kind);
            assert_eq!(span["logical_start"], (0x400 + start).to_string());
            assert!(
                span["labels"].as_array().unwrap().len() <= top_probe::layout::MAX_LABELS_PER_SPAN
            );
        }
        let page = call(
            &mut server,
            "disasm.export",
            json!({"version":2, "format":"vasm", "dialect":MAIN, "filter":filter}),
        )
        .unwrap();
        assert_eq!(page["digests"]["sha256"], image["sha256"]);
        let source = page["source"].as_str().unwrap();
        assert_eq!(source.matches("_Label_").count(), 300);
        assert_eq!(reconstruct(source, MAIN), [0x70, 2].repeat(150));
        filter["producer"] = 0.into();
    }
}

#[test]
fn integrity_claim_refuses_neo_source() {
    use top_core::ngcd::{NgcdExt, NgcdFirmwareClass, NgcdOptions};
    use top_host_api::{CdlConfig, CoreSession};

    // The CD system ROM is pinned even at the cold boot required by Verify.
    let (profile, firmware) = super::ngcd_firmware(&[0x60fe]);
    let system = top_core::System::ngcd_boot_with_options(
        profile,
        firmware,
        None,
        std::num::NonZeroU64::MIN,
        Box::default(),
        None,
        NgcdOptions::integrity_default(),
    )
    .unwrap();
    let mut core = top_session::NgcdSession::from_ngcd_system_with_firmware_class(
        system,
        NgcdFirmwareClass::Stock,
    );
    let probe = core.probe().unwrap();
    probe.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    let mut server = logs_server("ngcd");
    let session = server.session().unwrap();
    let frozen = crate::evidence::freeze(probe, &session.symbols)
        .unwrap()
        .unwrap();
    session.evidence.publish(Some(frozen));

    let request = json!({
        "version":2, "format":"vasm", "dialect":MAIN, "filter":{"store":3}, "limit":1
    });
    let page = call(&mut server, "disasm.export", request.clone()).unwrap();
    assert!(page["source"].as_str().unwrap().starts_with("    org 0\n"));
    core.enter_integrity_claim(top_session::IntegrityClaim::Verify)
        .unwrap();
    assert_eq!(
        call(&mut server, "disasm.export", request).unwrap_err(),
        "The session refused the operation."
    );
}
