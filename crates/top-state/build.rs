// SPDX-License-Identifier: MPL-2.0
//! Compiles `schemas/*.lock` (ADR-0003 §6.1) into the table the
//! File writer and reader check every chunk against.
//! Watch the directory only. Lint and history also catch a resurrected root
//! lock when Cargo reuses a previous build.
use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path};

fn main() {
    let dir = Path::new("../../schemas");
    println!("cargo:rerun-if-changed={}", dir.display());
    assert!(
        !Path::new("../../schema.lock").exists(),
        "move schema.lock rows to schemas/"
    );
    let mut locks = Vec::new();
    for entry in fs::read_dir(dir).expect("workspace schemas directory") {
        let entry = entry.expect("schema entry");
        let name = entry.file_name();
        if entry.file_type().unwrap().is_file()
            && !name.to_string_lossy().starts_with('.')
            && entry.path().extension().is_some_and(|ext| ext == "lock")
        {
            locks.push(entry.path());
        }
    }
    locks.sort();
    let mut layouts = BTreeMap::new();
    for lock in locks {
        for (index, line) in fs::read_to_string(&lock)
            .expect("read schema partition")
            .lines()
            .enumerate()
        {
            if line.trim().starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let location = format!("{}:{}", lock.display(), index + 1);
            let columns: Vec<_> = line.split_whitespace().collect();
            let [tag, version, digest] = columns.as_slice() else {
                panic!("invalid schema row at {location}: {line}")
            };
            assert!(
                tag.len() == 8
                    && tag.bytes().all(|b| b.is_ascii_hexdigit())
                    && version.bytes().all(|b| b.is_ascii_digit())
                    && digest.len() == 16
                    && digest.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid schema row at {location}: {line}"
            );
            let key = (
                u32::from_str_radix(tag, 16).expect(&location),
                version.parse::<u16>().expect(&location),
            );
            let digest = u64::from_str_radix(digest, 16).expect(&location);
            assert!(
                layouts.insert(key, digest).is_none(),
                "duplicate schema at {location}: {line}"
            );
        }
    }
    assert!(!layouts.is_empty(), "no schema rows");
    let mut output =
        String::from("#[allow(clippy::unreadable_literal)] const LAYOUTS:&[((u32,u16),u64)]=&[\n");
    for ((tag, version), digest) in layouts {
        writeln!(output, "(({tag},{version}),{digest}),").expect("write to String");
    }
    output.push_str("];");
    fs::write(
        Path::new(&env::var_os("OUT_DIR").expect("OUT_DIR")).join("schemas.rs"),
        output,
    )
    .expect("write schemas.rs");
}
