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
pub const M92_LABEL: &str = "Mega EverDrive PRO · Live Irem M92";
pub const SHARED_BYTES: usize = 16 * 1024 * 1024;
pub const PER_GAME_BYTES: usize = 512 * 1024;
const MAX_FILES: usize = 64;

/// Prepare the standard PRO board for the selected music and SD media.
///
/// # Errors
/// Returns a bounded host-media import error.
pub fn prepare(cue: Option<&Path>, sd: Option<&Path>) -> io::Result<ProMount> {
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

/// Select the PRO hardware independently of the cartridge revision.
/// Explicit M92 selection is for standalone 32X projects and requires no RBF.
/// With no CUE preference, the live kit uses a same-stem CUE when present.
/// An explicit empty preference disables music.
///
/// # Errors
/// Returns errors for unreadable kit media or invalid attachments.
pub fn prepare_cartridge(
    source: &Path,
    program: &[u8],
    standard_pro: bool,
    require_m92: bool,
    cue: Option<Option<&Path>>,
    sd: Option<&Path>,
) -> io::Result<Option<ProMount>> {
    let model = if require_m92 {
        Some(ProFpgaModel::IremM92)
    } else {
        cartridge_model(source, program, standard_pro)?
    };
    let Some(selected) = model.filter(|&model| model != ProFpgaModel::Ssf) else {
        return (standard_pro || model.is_some())
            .then(|| prepare(cue.flatten(), sd))
            .transpose();
    };
    let sibling = [source.with_extension("cue"), source.with_extension("CUE")]
        .into_iter()
        .find(|path| path.is_file());
    let music = if selected == ProFpgaModel::CartFxHur {
        cue.flatten()
    } else {
        cue.unwrap_or(sibling.as_deref())
    };
    let mut mount = prepare(music, sd)?;
    mount.fpga = selected;
    Ok(Some(mount))
}

/// Path for the model declaration attached to a single cartridge.
#[must_use]
pub fn model_path(source: &Path) -> std::path::PathBuf {
    let mut name = source.as_os_str().to_owned();
    name.push(".fpga");
    name.into()
}

// A per-image declaration also works for homebrew with a custom header.
// Folder-level hints apply only to SSF cartridges. Never execute an RBF.
/// Detect a PRO board without opening the disc or the save file.
///
/// # Errors
/// Returns an error for unreadable declarations and unsupported configurations.
pub fn cartridge_model(
    source: &Path,
    program: &[u8],
    standard_pro: bool,
) -> io::Result<Option<ProFpgaModel>> {
    if let Some(model) = model_file(&model_path(source))? {
        return Ok(Some(model));
    }
    if program.get(0x100..0x108) != Some(b"SEGA SSF") {
        return Ok(None);
    }
    let path = source.with_file_name("mega-pro.rbf");
    let Some(bytes) = optional_media(&path, SHARED_BYTES)? else {
        return Ok(None);
    };
    if let Some(model) = model_file(&source.with_file_name("mega-pro.rbf.ares"))? {
        return Ok(Some(model));
    }
    let digest = Sha1::digest(bytes);
    let model = ProFpgaModel::from_sha1(digest.into());
    if model == ProFpgaModel::Ssf && !standard_pro {
        return Err(io::Error::other(format!(
            "Unrecognized mega-pro.rbf (SHA-1 {digest:x}). Custom FPGA engines need a supported model. Only for standard SSF, select Mega EverDrive PRO in Game settings."
        )));
    }
    Ok(Some(model))
}

fn optional_media(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other(format!(
                "Expected a regular file at {}",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    read_bounded(&mut fs::File::open(path)?, limit).map(Some)
}

fn model_file(path: &Path) -> io::Result<Option<ProFpgaModel>> {
    let Some(bytes) = optional_media(path, 64)? else {
        return Ok(None);
    };
    let model = std::str::from_utf8(&bytes).unwrap_or_default().trim();
    match model {
        "m92" => Ok(Some(ProFpgaModel::IremM92)),
        "orfx" => Ok(Some(ProFpgaModel::Orfx)),
        "cartfx-hur" => Ok(Some(ProFpgaModel::CartFxHur)),
        "ssf" => Ok(Some(ProFpgaModel::Ssf)),
        name if !name.is_empty()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) =>
        {
            Err(io::Error::other(format!(
                "Unsupported Mega EverDrive PRO FPGA model '{name}' in {}. This build supports ssf, m92 (board 0), orfx and cartfx-hur.",
                path.display()
            )))
        }
        _ => Err(io::Error::other(format!(
            "Invalid FPGA model in {}. Expected ssf, m92, orfx or cartfx-hur.",
            path.display()
        ))),
    }
}

/// Check a folder with the same import and guest filesystem rules as launch.
///
/// # Errors
/// Returns the failing path and the import or card layout error.
pub fn validate_sd(root: &Path) -> io::Result<()> {
    let card = import_sd(root)?;
    top_core::cartridge::x32::edio::prepare(Some(card))
        .map(drop)
        .map_err(|error| at(root, &io::Error::other(error)))
}

fn at(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn import_sd(root: &Path) -> io::Result<ProVirtualSd> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut free = SHARED_BYTES;
    let mut visited = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).map_err(|error| at(&dir, &error))? {
            let entry = entry.map_err(|error| at(&dir, &error))?;
            let path = entry.path();
            let invalid = || at(&path, &io::Error::other(ProLoadError::InvalidSdCard));
            visited += 1;
            if visited > MAX_FILES * 4 {
                return Err(invalid());
            }
            let kind = entry.file_type().map_err(|error| at(&path, &error))?;
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() {
                if files.len() == MAX_FILES {
                    return Err(invalid());
                }
                let mut name = Vec::new();
                for part in path.strip_prefix(root).unwrap().components() {
                    let part = part.as_os_str().to_str().ok_or_else(invalid)?;
                    name.push(part);
                }
                let bytes = fs::File::open(&path)
                    .and_then(|mut file| read_bounded(&mut file, free))
                    .map_err(|error| at(&path, &error))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m92_sibling_configuration_does_not_select_an_unrelated_program() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("unrelated.32x");
        // An unrelated game must never attempt to read even an invalid RBF.
        fs::create_dir(dir.path().join("mega-pro.rbf")).unwrap();
        let rom_bytes = vec![0; PER_GAME_BYTES * 23];
        assert!(
            prepare_cartridge(&rom, &rom_bytes, false, false, None, None)
                .unwrap()
                .is_none()
        );
        let pro = prepare_cartridge(&rom, &rom_bytes, true, false, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(pro.fpga, ProFpgaModel::Ssf);
        assert!(pro.m92_host.is_none());
    }

    #[test]
    fn explicit_m92_accepts_rebuilt_programs_without_a_bitstream() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("demo.32x");
        let select = |program: &[u8], force| {
            prepare_cartridge(&rom, program, false, force, None, None)
                .unwrap()
                .unwrap()
                .fpga
        };
        assert_eq!(select(b"custom header", true), ProFpgaModel::IremM92);
        fs::write(dir.path().join("demo.32x.fpga"), "m92\n").unwrap();
        for revision in [b"first".as_slice(), b"rebuilt"] {
            assert_eq!(select(revision, false), ProFpgaModel::IremM92);
        }
        let other = dir.path().join("other.32x");
        assert!(
            prepare_cartridge(&other, b"other", false, false, None, None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn ssf_folder_model_is_scoped_and_unknown_engines_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("demo.32x");
        let mut bytes = vec![0; 0x200];
        bytes[0x100..0x108].copy_from_slice(b"SEGA SSF");
        let select = || prepare_cartridge(&rom, &bytes, false, false, None, None);
        assert!(select().unwrap().is_none());
        fs::write(dir.path().join("mega-pro.rbf"), b"unknown").unwrap();
        assert!(select().err().unwrap().to_string().contains("mega-pro.rbf"));
        let hint = dir.path().join("mega-pro.rbf.ares");
        {
            let name = "unknown-engine";
            fs::write(&hint, name).unwrap();
            assert!(select().err().unwrap().to_string().contains(name));
        }
        for (name, model) in [
            ("orfx", ProFpgaModel::Orfx),
            ("cartfx-hur", ProFpgaModel::CartFxHur),
        ] {
            fs::write(&hint, name).unwrap();
            assert_eq!(select().unwrap().unwrap().fpga, model);
        }
        fs::write(&hint, "m92").unwrap();
        assert_eq!(select().unwrap().unwrap().fpga, ProFpgaModel::IremM92);
        fs::write(dir.path().join("demo.32x.fpga"), "ssf").unwrap();
        assert_eq!(select().unwrap().unwrap().fpga, ProFpgaModel::Ssf);
    }
}
