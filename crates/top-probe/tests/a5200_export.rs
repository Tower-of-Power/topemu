// SPDX-License-Identifier: MPL-2.0
//! Synthetic 5200 payloads assembled back through both supported toolchains.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use top_core::cartridge::a5200::{Cartridge, Scheme};
use top_host_api::CdlFlags;
use top_probe::a5200::{
    A5200Symbols,
    export::{Dialect, export_source},
};

fn fixture(scheme: Scheme) -> (Cartridge, Vec<CdlFlags>) {
    let mut image = vec![0x71; scheme.payload_len()];
    let mut flags = vec![CdlFlags::NONE; image.len()];
    for (index, (bytes, coverage)) in image
        .chunks_mut(0x1000)
        .zip(flags.chunks_mut(0x1000))
        .enumerate()
    {
        bytes[..15].copy_from_slice(&[
            0xa9,
            0x43, // LDA #$43
            0xd0,
            0xfc, // BNE to LDA
            0x0a, // ASL A
            0xad,
            0x34,
            0, // absolute LDA in zero page
            0x07,
            0x81, // undocumented SLO
            0x00,
            0x42, // BRK with padding
            0xa9,
            0x02,                         // data that resembles an instruction
            u8::try_from(index).unwrap(), // distinguish physical spans
        ]);
        coverage[..14].copy_from_slice(&[
            CdlFlags::CODE,
            CdlFlags::OPERAND,
            CdlFlags::CODE,
            CdlFlags::OPERAND,
            CdlFlags::CODE,
            CdlFlags::CODE,
            CdlFlags::OPERAND,
            CdlFlags::OPERAND,
            CdlFlags::CODE,
            CdlFlags::OPERAND,
            CdlFlags::CODE,
            CdlFlags::OPERAND,
            CdlFlags::DATA_READ,
            CdlFlags::DATA_READ,
        ]);
        // An opcode that does not own its next physical byte.
        bytes[0xfff] = 0x4c;
        coverage[0xfff] = CdlFlags::CODE;
    }
    (Cartridge::new(scheme, image.into()).unwrap(), flags)
}

fn symbols() -> A5200Symbols {
    let mut names = A5200Symbols::default();
    names
        .add_label_table(
            "sample.lab",
            "Label table:\n00\t4000\tLOOP\n01\t4000\tLOOP\n",
        )
        .unwrap();
    names
}

#[test]
fn export_preserves_banks_names_and_coverage_classes() {
    let (cart, flags) = fixture(Scheme::SuperCart64);
    let source = export_source(&cart, &flags, &symbols(), Dialect::Ca65).unwrap();
    assert!(source.contains("sym_000000_0_LOOP:"));
    assert!(source.contains("sym_008000_0_LOOP:"));
    assert!(source.contains("BNE sym_008000_0_LOOP"));
    assert!(source.contains(".byte $AD, $34, $00 ; LDA $0034"));
    assert!(source.contains(".byte $07, $81 ; SLO $81"));
    assert!(source.contains(".byte $00, $42 ; BRK"));
    assert!(source.contains(".byte $A9, $02\n"));
    assert!(source.contains("; unexplored"));
    assert!(export_source(&cart, &flags[..1], &symbols(), Dialect::Mads).is_err());
}

fn assembler(variable: &str, name: &str) -> Option<PathBuf> {
    let program = PathBuf::from(std::env::var_os(variable).unwrap_or_else(|| name.into()));
    Command::new(&program).output().ok().map(|_| program)
}

static RUNS: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("a5200_export_{}_{run}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assemble(program: &Path, directory: &Path, arguments: &[&str]) {
    let output = Command::new(program)
        .current_dir(directory)
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}: {}{}",
        program.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn round_trip(dialect: Dialect, rebuild: impl Fn(&Path, &str)) {
    let directory = Scratch::new();
    for scheme in [
        Scheme::Linear4,
        Scheme::Linear16TwoChip,
        Scheme::BountyBob,
        Scheme::BountyBobFixedFirst,
        Scheme::SuperCart512,
    ] {
        let (cart, flags) = fixture(scheme);
        let source = export_source(&cart, &flags, &symbols(), dialect).unwrap();
        fs::write(directory.0.join("cart.asm"), &source).unwrap();
        rebuild(&directory.0, &source);
        let bytes = fs::read(directory.0.join("cart.bin")).unwrap();
        assert_eq!(bytes.len(), cart.rom().len(), "{scheme:?}");
        assert_eq!(
            bytes
                .iter()
                .zip(cart.rom())
                .position(|(actual, expected)| actual != expected),
            None,
            "{scheme:?}"
        );
    }
}

#[test]
fn ca65_round_trip() {
    let (Some(ca65), Some(ld65)) = (assembler("TOP_CA65", "ca65"), assembler("TOP_LD65", "ld65"))
    else {
        eprintln!("skipped: ca65 and ld65 are required (TOP_CA65 and TOP_LD65)");
        return;
    };
    round_trip(Dialect::Ca65, |directory, source| {
        let config: String = source
            .lines()
            .filter_map(|line| line.strip_prefix("; ld65 | "))
            .flat_map(|line| [line, "\n"])
            .collect();
        fs::write(directory.join("cart.cfg"), config).unwrap();
        assemble(&ca65, directory, &["cart.asm", "-o", "cart.o"]);
        assemble(
            &ld65,
            directory,
            &["-C", "cart.cfg", "cart.o", "-o", "cart.bin"],
        );
    });
}

#[test]
fn mads_round_trip() {
    let Some(mads) = assembler("TOP_MADS", "mads") else {
        eprintln!("skipped: no MADS (set TOP_MADS)");
        return;
    };
    round_trip(Dialect::Mads, |directory, _| {
        assemble(&mads, directory, &["cart.asm", "-o:cart.bin"]);
    });
}
