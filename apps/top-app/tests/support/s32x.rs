// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::Path};

#[path = "../../../../crates/top-session/tests/support/mars_cartridge.rs"]
mod mars_cartridge;
pub use mars_cartridge::{cartridge, firmware};

pub fn install(dir: &Path) {
    let bios = firmware();
    for (slot, file) in [
        ("m", bios.overlay.as_slice()),
        ("master", bios.master.as_slice()),
        ("slave", bios.slave.as_slice()),
    ] {
        fs::write(dir.join(slot), file).unwrap();
    }
    fs::write(
        dir.join("config.toml"),
        format!("[bios]\nfolder = {}\n", serde_json::to_string(dir).unwrap()),
    )
    .unwrap();
    fs::write(dir.join("fixture.md"), cartridge()).unwrap();
}
