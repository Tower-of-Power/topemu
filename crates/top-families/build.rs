// SPDX-License-Identifier: MPL-2.0
//! Collect the declarations of `src/family/` and `src/listed/` (ADR-0064 §2.1).
//!
//! A new file needs no registration. This script reads file names only, never
//! what is in a file: a wrong name, a missing constant or a wrong type fails
//! where the generated code names it.
//!
//! The generated `mod` lines hold the absolute path of the checkout, so a build
//! cache does not share this crate between checkouts. Crates above it are not
//! affected. Keep it small.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let source =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it")).join("src");
    let family = stems(&source.join("family"));
    let listed = stems(&source.join("listed"));

    let mut out = String::new();
    modules(&mut out, &source, "family", &family);
    modules(&mut out, &source, "listed", &listed);

    out.push_str(
        "/// Supported content families, including families that boot more than one\n\
         /// medium. One for each file of `src/family/`, whose header describes it.\n\
         ///\n\
         /// The numeric value follows the file order and changes when a system is\n\
         /// added. Never store it, send it or put it in an identity: use `key`.\n\
         #[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub enum Family {\n",
    );
    variants(&mut out, &family);
    out.push_str(
        "}\n\n/// One row of the library: a file of `src/family/` or `src/listed/`.\n\
         ///\n\
         /// The numeric value follows the file order and changes when a system is\n\
         /// added. It is an index in memory. Never store it, send it or put it in an\n\
         /// identity: use `key`.\n\
         #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]\n\
         pub enum System {\n    /// Every game, whatever its system.\n    #[default]\n    All,\n",
    );
    variants(&mut out, &family);
    variants(&mut out, &listed);
    out.push_str("}\n\n");

    table(&mut out, "FAMILIES: &[Family]", &family, |stem| {
        format!("Family::{}", camel(stem))
    });
    table(&mut out, "FAMILY_DECLS: &[&FamilyDecl]", &family, |stem| {
        format!("&family::{stem}::FAMILY")
    });
    table(&mut out, "FAMILY_SYSTEMS: &[System]", &family, |stem| {
        format!("System::{}", camel(stem))
    });
    // `All` has no file. It is first, as in `System`.
    let systems: Vec<(&str, &String)> = family
        .iter()
        .map(|stem| ("family", stem))
        .chain(listed.iter().map(|stem| ("listed", stem)))
        .collect();
    out.push_str("const SYSTEMS: &[System] = &[\n    System::All,\n");
    for (_, stem) in &systems {
        writeln!(out, "    System::{},", camel(stem)).unwrap();
    }
    out.push_str("];\nconst SYSTEM_DECLS: &[&SystemDecl] = &[\n    &ALL_GAMES,\n");
    for (directory, stem) in &systems {
        writeln!(out, "    &{directory}::{stem}::SYSTEM,").unwrap();
    }
    out.push_str("];\n");

    let path = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it")).join("families.rs");
    fs::write(path, out).expect("write the table of families");
}

fn modules(out: &mut String, source: &Path, directory: &str, stems: &[String]) {
    writeln!(out, "mod {directory} {{").unwrap();
    for stem in stems {
        let path = source.join(directory).join(format!("{stem}.rs"));
        // A string literal: the path may hold a backslash or a quote.
        let path = path.to_str().expect("the checkout's path is UTF-8");
        writeln!(out, "    #[path = {path:?}]\n    pub mod {stem};").unwrap();
    }
    out.push_str("}\n\n");
}

fn variants(out: &mut String, stems: &[String]) {
    for stem in stems {
        writeln!(out, "    {},", camel(stem)).unwrap();
    }
}

fn table(out: &mut String, name: &str, stems: &[String], item: impl Fn(&str) -> String) {
    writeln!(out, "const {name} = &[").unwrap();
    for stem in stems {
        writeln!(out, "    {},", item(stem)).unwrap();
    }
    out.push_str("];\n");
}

/// The names of the `.rs` files of a directory without the ending, sorted.
fn stems(directory: &Path) -> Vec<String> {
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
fn camel(stem: &str) -> String {
    stem.split('_')
        .flat_map(|word| {
            let (first, rest) = word.split_at(1);
            [first.to_uppercase(), rest.to_owned()]
        })
        .collect()
}
