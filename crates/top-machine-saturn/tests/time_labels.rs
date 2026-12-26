// SPDX-License-Identifier: MPL-2.0
//! Only the 68000 sound adapter uses board-stamped cycles. CPU and DMA
//! requests from the SH7604 use processor-local time until the Saturn
//! adapter maps them onto the board clock.

use std::{
    fs,
    path::{Path, PathBuf},
};

const CRATES: [&str; 8] = [
    "top-saturn",
    "top-scu",
    "top-smpc",
    "top-vdp1",
    "top-vdp2",
    "top-scsp",
    "top-cdblock",
    "top-machine-saturn",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_saturn_module_uses_mega_drive_time() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in CRATES {
        for part in ["src", "tests", "benches", "examples"] {
            let dir = crates.join(name).join(part);
            if dir.is_dir() {
                sources(&dir, &mut files);
            }
        }
    }
    let sound = Path::new("top-machine-saturn/src/sound.rs");
    assert!(files.iter().any(|file| file.ends_with(sound)));
    let itself = Path::new("top-machine-saturn/tests/time_labels.rs");
    for file in files.iter().filter(|file| !file.ends_with(itself)) {
        let text = fs::read_to_string(file).unwrap();
        for (index, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap();
            let place = || format!("{}:{}", file.display(), index + 1);
            // The clock of the 68000 has the right label.
            let code = if file.ends_with(sound) {
                code.replace("domain: DomainId::Saturn,", "")
            } else {
                code.to_owned()
            };
            // The last one is a time built from its parts.
            for label in ["Time::md", "DomainId::Md", "domain:"] {
                assert!(!code.contains(label), "{}: {label}", place());
            }
            if !file.ends_with(sound) {
                assert!(!code.contains("CycleReq"), "{}: CycleReq", place());
            }
        }
    }
}
