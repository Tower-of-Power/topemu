// SPDX-License-Identifier: MPL-2.0
//! Compiles the checked-in `schema.lock` (ADR-0003 §6.1) into the table the
//! File writer and reader check every chunk against.
use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path};

fn main() {
    let lock = Path::new("../../schema.lock");
    println!("cargo:rerun-if-changed={}", lock.display());
    let mut layouts = BTreeMap::new();
    for line in fs::read_to_string(lock)
        .expect("schema.lock at the workspace root")
        .lines()
        .filter(|l| !l.trim().starts_with('#') && !l.trim().is_empty())
    {
        let columns: Vec<_> = line.split_whitespace().collect();
        let [tag, version, digest] = columns.as_slice() else {
            panic!("invalid schema.lock row {line}")
        };
        let key = (
            u32::from_str_radix(tag, 16).expect("hex chunk tag"),
            version.parse::<u16>().expect("chunk version"),
        );
        assert!(
            layouts
                .insert(key, u64::from_str_radix(digest, 16).expect("hex digest"))
                .is_none(),
            "duplicate schema {line}"
        );
    }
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
