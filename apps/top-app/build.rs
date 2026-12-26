// SPDX-License-Identifier: MPL-2.0
use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

#[path = "../../crates/top-families/build/files.rs"]
mod files;

mod identity {
    include!("../../build.rs");

    pub(super) fn set() {
        main();
    }
}

fn main() {
    identity::set();
    collect_families();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=topemu.rc");
        println!("cargo:rerun-if-changed=../../assets/icon/topemu.ico");
        embed_resource::compile("topemu.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("embed TopEmu executable icon");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_clang_runtime();
    }
}

/// SDL3 is compiled from source against the build machine's SDK. When that
/// SDK is newer than the deployment target, SDL's `@available` checks call
/// `__isPlatformVersionAtLeast` from clang's compiler runtime, and rustc
/// links with `-nodefaultlibs`, so the runtime has to be named here.
fn link_clang_runtime() {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let resource_dir = std::process::Command::new(&cc)
        .arg("--print-resource-dir")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
    let Some(resource_dir) = resource_dir else {
        println!("cargo:warning=`{cc} --print-resource-dir` failed; not linking clang_rt.osx");
        return;
    };
    let darwin = std::path::Path::new(&resource_dir)
        .join("lib")
        .join("darwin");
    if darwin.join("libclang_rt.osx.a").is_file() {
        println!("cargo:rustc-link-search=native={}", darwin.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    } else {
        println!(
            "cargo:warning=no libclang_rt.osx.a under {}",
            darwin.display()
        );
    }
}

/// Collect the families of `src/family/` (ADR-0064 §2.1). A family without a
/// file there has the defaults.
fn collect_families() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../crates/top-families/build/files.rs");
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let directory = source.join("src/family");
    let families = files::stems(&directory);

    let mut out = String::new();
    files::modules(&mut out, &directory, &families);
    out.push_str("static FAMILIES: &[(Family, &dyn FamilyDesktop)] = &[\n");
    for stem in &families {
        let family = files::camel(stem);
        writeln!(out, "    (Family::{family}, {stem}::DESKTOP),").unwrap();
    }
    out.push_str("];\n");

    let path = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it")).join("family.rs");
    fs::write(path, out).expect("write the table of families");
}
