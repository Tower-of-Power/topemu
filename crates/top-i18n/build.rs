// SPDX-License-Identifier: MPL-2.0
//! Generate the embedded catalogue table from the `locales/` directory.
//!
//! Each `locales/<tag>/` with `.ftl` files becomes one constant named after
//! the tag (`pt-BR` is `PT_BR`): every `.ftl` file in it, sorted by name. A
//! new file needs no registration, so a system family adds its strings
//! without touching a file another family edits (ADR-0023 §3).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let locales = manifest.join("../../locales");
    // Cargo scans a directory recursively: added, removed and edited files
    // all rerun this script.
    println!("cargo:rerun-if-changed={}", locales.display());

    let mut table = String::new();
    for tag in names(&locales) {
        let files: Vec<String> = names(&locales.join(&tag))
            .into_iter()
            .filter(|name| Path::new(name).extension().is_some_and(|ext| ext == "ftl"))
            .collect();
        if files.is_empty() {
            continue;
        }
        let constant = tag.replace('-', "_").to_uppercase();
        writeln!(table, "/// Every file of `locales/{tag}/`, by name.").unwrap();
        writeln!(table, "pub(crate) const {constant}: &[(&str, &str)] = &[").unwrap();
        for file in files {
            writeln!(
                table,
                "    ({file:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \
                 \"/../../locales/{tag}/{file}\"))),"
            )
            .unwrap();
        }
        writeln!(table, "];").unwrap();
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it"));
    fs::write(out.join("catalogues.rs"), table).expect("write the catalogue table");
}

/// The entry names of a directory, sorted; none when `path` is a file.
fn names(path: &Path) -> Vec<String> {
    if !path.is_dir() {
        return Vec::new();
    }
    let mut names: Vec<String> = fs::read_dir(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        .map(|entry| {
            let name = entry.expect("read a directory entry").file_name();
            name.into_string().expect("locale file names are UTF-8")
        })
        .collect();
    names.sort();
    names
}
