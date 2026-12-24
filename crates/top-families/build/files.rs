// SPDX-License-Identifier: MPL-2.0
//! A directory with one file for each system, for the build scripts that collect
//! one (ADR-0064 §2.1). They read file names only.
//!
//! The generated `mod` lines hold the absolute path of the checkout, because the
//! text is in `OUT_DIR`. `cargo fmt` does not follow them, so
//! `tools/arch_lint.py` has the list of these directories and checks them.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Write `pub mod` lines for the files of a directory.
pub fn modules(out: &mut String, directory: &Path, stems: &[String]) {
    for stem in stems {
        let path = directory.join(format!("{stem}.rs"));
        // A string literal: the path may hold a backslash or a quote.
        let path = path.to_str().expect("the checkout's path is UTF-8");
        writeln!(out, "#[path = {path:?}]\npub mod {stem};").unwrap();
    }
}

/// The names of the `.rs` files of a directory without the ending, sorted.
pub fn stems(directory: &Path) -> Vec<String> {
    // Added, removed and edited files all rerun this script.
    println!("cargo:rerun-if-changed={}", directory.display());
    let mut stems: Vec<String> = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
        .map(|entry| entry.expect("read a directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .map(|path| {
            let stem = path.file_stem().and_then(|stem| stem.to_str());
            let stem = stem.expect("family file names are UTF-8");
            let word = |word: &str| {
                word.starts_with(|first: char| first.is_ascii_lowercase())
                    && word
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            };
            assert!(
                stem.split('_').all(word),
                "{}: name the file in lower-case words joined by `_`, each starting with a letter",
                path.display()
            );
            stem.to_owned()
        })
        .collect();
    stems.sort();
    stems
}

/// `pc_engine` is `PcEngine`.
pub fn camel(stem: &str) -> String {
    stem.split('_')
        .flat_map(|word| {
            let (first, rest) = word.split_at(1);
            [first.to_uppercase(), rest.to_owned()]
        })
        .collect()
}
