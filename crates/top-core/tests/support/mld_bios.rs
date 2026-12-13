// SPDX-License-Identifier: MPL-2.0
//! Optional private Mega LD qualification corpus. The repository holds hashes.
extern crate std;

use core::fmt::Write as _;
use top_core::{CdBios, CdBiosStatus, CdModel, SegaPacBios};

pub(crate) fn owner_bios(row: SegaPacBios) -> Option<CdBios> {
    use std::{env, fs, path::PathBuf};
    let root = env::var_os("TOP_CORPUS_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME").map(|home| PathBuf::from(home).join("corpus/tower-of-power"))
        })?;
    let mut hash = std::string::String::with_capacity(64);
    for byte in row.sha256() {
        write!(hash, "{byte:02x}").unwrap();
    }
    let path = root.join("firmware/sha256").join(std::format!("{hash}.md"));
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            std::eprintln!("Sega PAC T1 skipped: missing {}", path.display());
            return None;
        }
        Err(err) => panic!("{}: {err}", path.display()),
    };
    let bios = CdBios::new(
        bytes.into_boxed_slice(),
        row.region(),
        CdModel::Model1,
        CdBiosStatus::Verified,
    )
    .unwrap();
    assert_eq!(
        bios.identity().sha256,
        row.sha256(),
        "Sega PAC BIOS hash mismatch at {}",
        path.display()
    );
    Some(bios)
}
