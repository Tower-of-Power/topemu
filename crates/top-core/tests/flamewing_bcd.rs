// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use top_core::{Board, Play, RunOutcome, Time};

#[allow(dead_code)]
mod support;

// The ROM formats its final report in work RAM for the VDP. Each row has
// 64 tile words, with the ASCII character in the low byte.
fn report_row(ram: &[u8], row: usize) -> String {
    let start = 2 * (64 * row + 8);
    ram[start..start + 42]
        .chunks_exact(2)
        .map(|tile| char::from(tile[1]))
        .collect()
}

#[test]
#[ignore = "requires the private flamewing BCD verifier in TOP_CORPUS_DIR"]
fn flamewing_bcd_verifier() {
    let root = PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("set TOP_CORPUS_DIR"));
    let (hash, path) = include_str!("../../../corpus/testroms/flamewing-bcd.sha256")
        .trim_end()
        .split_once("  ")
        .unwrap();
    let rom = std::fs::read(root.join(path)).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&rom)), hash);
    let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
    for chunk in 1..=64 {
        let cut = Time::md(chunk * 50_000_000);
        assert_eq!(
            md.run_until(&mut Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        let last = report_row(md.work_ram(), 3);
        if last.ends_with(' ') && last.starts_with(" nbcd  $") {
            for (row, op) in ["abcd", "sbcd", "nbcd"].into_iter().enumerate() {
                let report = report_row(md.work_ram(), row + 1);
                assert_eq!(report, format!(" {op}  $00000 $00000 "));
            }
            return;
        }
    }
    panic!(
        "verifier did not publish its final report: {:?}",
        (0..4)
            .map(|row| report_row(md.work_ram(), row))
            .collect::<Vec<_>>()
    );
}
