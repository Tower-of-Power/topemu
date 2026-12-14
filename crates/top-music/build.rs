// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, process::Command};

fn watch(path: &std::path::Path) {
    println!("cargo:rerun-if-changed={}", path.display());
    if let Ok(entries) = fs::read_dir(path) {
        let mut children: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort();
        for child in children {
            watch(&child);
        }
    }
}

fn main() {
    const SOURCE: &str = "../../firmware/md-sound";
    const PREBUILT: &str = "TOP_MD_SOUND_RUNTIME";
    for dir in [
        SOURCE,
        "../../firmware/sms-sound",
        "../../firmware/ngcd-sound",
    ] {
        watch(std::path::Path::new(dir));
    }
    println!("cargo:rerun-if-env-changed=TOP_X32_SDK");
    println!("cargo:rerun-if-env-changed={PREBUILT}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    if let Some(built) = env::var_os(PREBUILT) {
        let built = PathBuf::from(built);
        for line in include_str!("../../firmware/md-sound/runtime.sha256")
            .lines()
            .chain(include_str!("../../firmware/sms-sound/runtime.sha256").lines())
            .chain(include_str!("../../firmware/ngcd-sound/runtime.sha256").lines())
        {
            let (digest, name) = line.split_once("  ").expect("runtime manifest entry");
            let path = built.join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes =
                fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            assert_eq!(format!("{:x}", Sha256::digest(&bytes)), digest, "{name}");
            fs::write(out.join(name), bytes).unwrap();
        }
    } else {
        assert!(
            Command::new("bash")
                .arg(format!("{SOURCE}/build-runtime.sh"))
                .arg(out)
                .status()
                .expect("run firmware/md-sound/build-runtime.sh")
                .success(),
            "assemble TopSound runtime with binutils (tools/build-x32-binutils.sh --z80)"
        );
    }
}
