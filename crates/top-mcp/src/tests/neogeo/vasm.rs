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
fn integrity_claim_refuses_neo_source() {
    let mut server = logs_server("claimed");
    assert!(
        call(
            &mut server,
            "disasm.export",
            json!({
                "version":2, "format":"vasm", "dialect":MAIN, "filter":{"store":256}
            })
        )
        .is_err()
    );
}
