// SPDX-License-Identifier: MPL-2.0
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    const SOURCE: &str = "../../firmware/md-tmss";
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-env-changed=TOP_X32_SDK");
    println!("cargo:rerun-if-env-changed=TOP_OPEN_TMSS_BUILD");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("md-tmss.bin");
    if let Some(built) = env::var_os("TOP_OPEN_TMSS_BUILD") {
        // Release jobs on other hosts consume the image assembled on Linux.
        // Accept only this revision of our open firmware.
        use sha2::{Digest, Sha256};
        let path = PathBuf::from(built);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(path).expect("read assembled open TMSS image");
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            include_str!("../../firmware/md-tmss/sha256").trim()
        );
        fs::write(out, bytes).unwrap();
    } else {
        assert!(
            Command::new("bash")
                .arg(format!("{SOURCE}/build.sh"))
                .arg(out)
                .status()
                .expect("run firmware/md-tmss/build.sh")
                .success(),
            "assemble open TMSS firmware with m68k-elf binutils (tools/build-x32-binutils.sh)"
        );
    }
}
