// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    const SOURCE: &str = "../../firmware/md-tmss";
    // The files that decide the image. The README does not. List a new input here,
    // or a change to it will not rebuild the image.
    for file in ["boot.s", "build.sh", "sha256"] {
        println!("cargo:rerun-if-changed={SOURCE}/{file}");
    }
    println!("cargo:rerun-if-env-changed=TOP_X32_SDK");
    println!("cargo:rerun-if-env-changed=TOP_OPEN_TMSS_BUILD");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("md-tmss.bin");
    let bytes = if let Some(built) = env::var_os("TOP_OPEN_TMSS_BUILD") {
        // Release jobs on other hosts consume the image assembled on Linux.
        let path = PathBuf::from(built);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(path).expect("read assembled open TMSS image");
        fs::write(&out, &bytes).unwrap();
        bytes
    } else {
        assert!(
            Command::new("bash")
                .arg(format!("{SOURCE}/build.sh"))
                .arg(&out)
                .status()
                .expect("run firmware/md-tmss/build.sh")
                .success(),
            "assemble open TMSS firmware with m68k-elf binutils (tools/build-x32-binutils.sh)"
        );
        fs::read(&out).expect("read assembled open TMSS image")
    };
    // Accept only the committed revision, whichever host assembled it.
    let digest =
        fs::read_to_string(format!("{SOURCE}/sha256")).expect("read firmware/md-tmss/sha256");
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        digest.trim(),
        "the open TMSS image does not match firmware/md-tmss/sha256; after an intended change \
         to boot.s, write the new digest there"
    );
}
