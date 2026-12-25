// SPDX-License-Identifier: MPL-2.0
//! Collect the families of `src/family/` (ADR-0064 §2.1). A new file needs no
//! registration; its name is that of the declaration in `top-families`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

use files::{camel, modules, stems};

#[path = "../top-families/build/files.rs"]
mod files;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../top-families/build/files.rs");
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let directory = source.join("src/family");
    let families = stems(&directory);

    let mut out = String::new();
    modules(&mut out, &directory, &families);
    out.push_str(
        "/// The families that answer here: one for each file of `src/family/`.\n\
         pub static FAMILIES: &[(Family, &dyn FamilyRuntime)] = &[\n",
    );
    for stem in &families {
        writeln!(out, "    (Family::{}, {stem}::RUNTIME),", camel(stem)).unwrap();
    }
    out.push_str("];\n");

    let path = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it")).join("family.rs");
    fs::write(path, out).expect("write the table of families");
}
