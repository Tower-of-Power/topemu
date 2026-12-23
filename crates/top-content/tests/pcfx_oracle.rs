// SPDX-License-Identifier: MPL-2.0
//! Offline PC-FX oracle consumer. See docs/tools/PCFX-ORACLE.md.

#[path = "../../../testroms/pcfx/v810.rs"]
mod v810;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use v810::{
    Asm, BOOT_BASE, MAILBOX_ADDR, MAILBOX_MAGIC, MAILBOX_PASS, MAILBOX_RESULT, RESET_PC,
    boot_image, mailbox_image, mailbox_program,
};

const SOURCE: &str = "46e09734a9204c0bee09736bc54c68ba358abf55";
const PROFILE: &str = "pcfxemu-accurate-v1";
const SCENARIOS: [&str; 2] = ["mailbox", "mailbox-io"];

fn io_prefix() -> Vec<u8> {
    let mut asm = Asm::new();
    asm.op32(0x28, 0, 4, 1); // MOVEA 1, r0, r4
    asm.op32(0x3d, 0, 4, 0x0c80); // OUT.H r4, 0xc80[r0]
    asm.op32(0x39, 0, 5, 0x0c80); // IN.H 0xc80[r0], r5
    asm.op32(0x33, 0, 6, 0x1000); // LD.W 0x1000[r0], r6
    asm.finish()
}

fn fixture(scenario: &str) -> Vec<u8> {
    match scenario {
        "mailbox" => mailbox_image(),
        "mailbox-io" => {
            let mut program = io_prefix();
            program.extend(mailbox_program());
            boot_image(&program)
        }
        _ => panic!("unknown PC-FX oracle scenario {scenario}"),
    }
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    evidence: String,
    runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    scenario: String,
    profile: String,
    source: String,
    binary_sha256: String,
    boot_sha256: String,
    observations: Observations,
}

#[derive(Deserialize)]
struct Observations {
    trace_rows: usize,
    trace_sha256: String,
    ram_sha256: String,
    mailbox: [u32; 3],
    video: Vec<Video>,
    audio: Audio,
}

#[derive(Deserialize)]
struct Video {
    width: u32,
    height: u32,
    fnv64: String,
}

#[derive(Deserialize)]
struct Audio {
    sample_frames: usize,
    sha256: String,
}

fn assert_hex(text: &str, len: usize) {
    assert_eq!(text.len(), len);
    assert!(
        text.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}

fn check_capture(directory: &Path, run: &Run) {
    let trace = std::fs::read(directory.join("trace.jsonl")).unwrap();
    assert!(trace.starts_with(b"pcfx-trace-v1\n"));
    let text = std::str::from_utf8(&trace).unwrap();
    assert_eq!(text.lines().skip(1).count(), run.observations.trace_rows);
    assert_eq!(
        format!("{:x}", Sha256::digest(trace)),
        run.observations.trace_sha256
    );

    let ram = std::fs::read(directory.join("ram.bin")).unwrap();
    assert_eq!(ram.len(), 0x20_0000);
    let start = usize::try_from(MAILBOX_ADDR).unwrap();
    for (bytes, expected) in ram[start..start + 12]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(run.observations.mailbox)
    {
        assert_eq!(u32::from_le_bytes(*bytes), expected);
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(ram)),
        run.observations.ram_sha256
    );
}

#[test]
fn pcfx_oracle_fixtures_and_manifest() {
    let manifest: Manifest =
        serde_json::from_str(include_str!("../../../testroms/pcfx/oracle.manifest.json")).unwrap();
    assert_eq!(manifest.schema, 1);
    assert_eq!(manifest.evidence, "differential-agreement");

    let done = mailbox_program().len() - 2;
    assert_eq!(BOOT_BASE + u32::try_from(done).unwrap(), 0xfff0_0030);
    assert_eq!(
        BOOT_BASE + u32::try_from(done + io_prefix().len()).unwrap(),
        0xfff0_0040
    );
    for scenario in SCENARIOS {
        let image = fixture(scenario);
        let reset = usize::try_from(RESET_PC - BOOT_BASE).unwrap();
        assert_eq!(image.len(), v810::BOOT_SIZE);
        assert!(image[reset..reset + 10].iter().any(|&byte| byte != 0));
    }
    assert_eq!(MAILBOX_ADDR, 0x1000);

    // Empty until the Stage 1 qualification pass records both fixture runs.
    if manifest.runs.is_empty() {
        return;
    }
    assert_eq!(manifest.runs.len(), SCENARIOS.len());
    let captures = std::env::var_os("TOP_PCFX_ORACLE_DIR");
    for (run, scenario) in manifest.runs.iter().zip(SCENARIOS) {
        assert_eq!(run.scenario, scenario);
        assert_eq!(run.source, SOURCE);
        assert_eq!(run.profile, PROFILE);
        assert_hex(&run.binary_sha256, 64);
        assert_eq!(
            run.boot_sha256,
            format!("{:x}", Sha256::digest(fixture(scenario)))
        );
        let observations = &run.observations;
        assert_eq!(
            observations.mailbox,
            [MAILBOX_MAGIC, MAILBOX_PASS, MAILBOX_RESULT]
        );
        assert!(observations.trace_rows > 4);
        assert_hex(&observations.trace_sha256, 64);
        assert_hex(&observations.ram_sha256, 64);
        assert_eq!(observations.video.len(), 2);
        for field in &observations.video {
            assert!(field.width > 0 && field.height > 0);
            assert_hex(&field.fnv64, 16);
        }
        assert!(observations.audio.sample_frames > 0);
        assert_hex(&observations.audio.sha256, 64);
        if let Some(directory) = &captures {
            check_capture(&Path::new(directory).join(format!("{scenario}-a")), run);
        }
    }
    assert_eq!(
        manifest.runs[0].binary_sha256,
        manifest.runs[1].binary_sha256
    );
}

#[test]
#[ignore = "writes synthetic boot images into TOP_PCFX_FIXTURE_DIR for Stage 1"]
fn export_pcfx_oracle_fixtures() {
    let output = std::env::var_os("TOP_PCFX_FIXTURE_DIR").expect("set TOP_PCFX_FIXTURE_DIR");
    let output = Path::new(&output);
    for scenario in SCENARIOS {
        std::fs::write(output.join(format!("{scenario}.bin")), fixture(scenario)).unwrap();
    }
}
