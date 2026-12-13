// SPDX-License-Identifier: MPL-2.0
//! Prepare host media for the emulator-only Mega `EverDrive` PRO.

use std::{
    fs,
    io::{self, Read},
    path::Path,
};

use sha1::{Digest, Sha1};
use top_core::{ProFpgaModel, ProLoadError, ProMount, ProSdFile, ProVirtualSd};

pub const KEY: &str = "mega-everdrive-pro-32x";
pub const LABEL: &str = "Mega EverDrive PRO (emulator-only)";
pub const SHARED_BYTES: usize = 16 * 1024 * 1024;
pub const PER_GAME_BYTES: usize = 512 * 1024;
const MAX_FILES: usize = 64;

/// Resolve the optional sibling configuration before importing audio.
///
/// # Errors
/// Returns a typed refusal for the known Irem M92 configuration or a
/// bounded host-media import error.
pub fn prepare(source: &Path, cue: Option<&Path>, sd: Option<&Path>) -> io::Result<ProMount> {
    let path = source.with_file_name("mega-pro.rbf");
    match fs::File::open(&path) {
        Ok(mut file) => {
            let bytes = read_bounded(&mut file, SHARED_BYTES)?;
            let model = ProFpgaModel::from_sha1(Sha1::digest(&bytes).into());
            if model == ProFpgaModel::IremM92 {
                return Err(io::Error::other(ProLoadError::UnsupportedFpga(model)));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let music = cue
        .map(|cue| top_content::import_pro_cue(cue, &top_content::ImportOptions::default()))
        .transpose()
        .map_err(io::Error::other)?;
    let sd = sd.map(import_sd).transpose()?;
    Ok(ProMount {
        music,
        sd,
        ..ProMount::default()
    })
}

fn import_sd(root: &Path) -> io::Result<ProVirtualSd> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut free = SHARED_BYTES;
    let mut visited = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            visited += 1;
            if visited > MAX_FILES * 4 {
                return Err(io::Error::other(ProLoadError::InvalidSdCard));
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file() {
                if files.len() == MAX_FILES {
                    return Err(io::Error::other(ProLoadError::InvalidSdCard));
                }
                let path = entry.path();
                let mut name = Vec::new();
                for part in path.strip_prefix(root).unwrap().components() {
                    let part = part
                        .as_os_str()
                        .to_str()
                        .ok_or_else(|| io::Error::other(ProLoadError::InvalidSdCard))?;
                    name.push(part);
                }
                let bytes = read_bounded(&mut fs::File::open(&path)?, free)?;
                free -= bytes.len();
                files.push(ProSdFile {
                    path: name.join("/"),
                    data: bytes.into_boxed_slice(),
                });
            }
        }
    }
    Ok(ProVirtualSd {
        capacity: SHARED_BYTES,
        rom_path: "/SHFX.32X".into(),
        files,
    })
}

fn read_bounded(file: &mut fs::File, bound: usize) -> io::Result<Vec<u8>> {
    if !file.metadata()?.is_file() || file.metadata()?.len() > bound as u64 {
        return Err(io::Error::other(
            "Mega EverDrive PRO media exceeds its size limit.",
        ));
    }
    let mut bytes = Vec::new();
    file.take(bound as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > bound {
        return Err(io::Error::other(
            "Mega EverDrive PRO media exceeds its size limit.",
        ));
    }
    Ok(bytes)
}
