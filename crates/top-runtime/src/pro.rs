// SPDX-License-Identifier: MPL-2.0
//! Prepare host media for the emulator-only Mega `EverDrive` PRO.

use std::{
    fs,
    io::{self, Read},
    path::Path,
};

use sha1::{Digest, Sha1};
use top_core::{M92HostFactory, ProFpgaModel, ProLoadError, ProMount, ProSdFile, ProVirtualSd};

#[cfg(any(unix, windows))]
#[allow(unsafe_code)] // Explicitly trusted native code, confined to the M92 C ABI adapter.
mod m92_host;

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

/// Prepare a cartridge PRO mount when selected, or recognise the live M92 kit
/// by both media hashes. An explicit M92 request requires the matching kit.
/// With no CUE preference, the live kit uses a same-stem CUE when present.
/// An explicit empty preference disables music.
///
/// # Errors
/// Returns errors for unreadable kit media, missing native host or invalid attachments.
pub fn prepare_cartridge(
    source: &Path,
    program: &[u8],
    standard_pro: bool,
    require_m92: bool,
    cue: Option<Option<&Path>>,
    sd: Option<&Path>,
) -> io::Result<Option<ProMount>> {
    let m92 = is_m92_kit(source, program)?;
    if !m92 {
        if require_m92 {
            return Err(io::Error::other(
                "Live M92 requires the R-Type Leo V27 cartridge and its matching sibling mega-pro.rbf.",
            ));
        }
        return standard_pro.then(|| prepare(cue.flatten(), sd)).transpose();
    }

    let host = std::env::var_os("TOP_M92_HOST")
        .ok_or_else(|| io::Error::other(ProLoadError::MissingM92Host))?;
    let m92_host = trusted_host(Path::new(&host))?;
    let sibling = [source.with_extension("cue"), source.with_extension("CUE")]
        .into_iter()
        .find(|path| path.is_file());
    let mut mount = prepare(cue.unwrap_or(sibling.as_deref()), sd)?;
    mount.fpga = ProFpgaModel::IremM92;
    mount.m92_host = Some(m92_host);
    Ok(Some(mount))
}

fn is_m92_kit(source: &Path, program: &[u8]) -> io::Result<bool> {
    const V27: [u8; 20] = [
        0x40, 0xbe, 0x0f, 0x7e, 0x04, 0xbb, 0x26, 0xdc, 0xaa, 0x75, 0x51, 0xf3, 0xdf, 0x7e, 0x68,
        0xfd, 0x7a, 0xc8, 0xb3, 0xf2,
    ];
    if program.len() != 23 * PER_GAME_BYTES || Sha1::digest(program)[..] != V27 {
        return Ok(false);
    }
    let path = source.with_file_name("mega-pro.rbf");
    match fs::File::open(path) {
        Ok(mut file) => {
            let bytes = read_bounded(&mut file, SHARED_BYTES)?;
            Ok(ProFpgaModel::from_sha1(Sha1::digest(bytes).into()) == ProFpgaModel::IremM92)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn trusted_host(path: &Path) -> io::Result<M92HostFactory> {
    if !path.is_absolute() {
        return Err(io::Error::other(
            "TOP_M92_HOST must be an absolute path to a trusted native library.",
        ));
    }
    let path = fs::canonicalize(path)
        .map_err(|error| io::Error::other(format!("TOP_M92_HOST {}: {error}", path.display())))?;
    if !path.is_file() {
        return Err(io::Error::other(
            "TOP_M92_HOST must name a regular native library file.",
        ));
    }
    #[cfg(any(unix, windows))]
    {
        Ok(std::sync::Arc::new(move || {
            Box::new(m92_host::NativeHost::new(path.clone()))
        }))
    }
    #[cfg(not(any(unix, windows)))]
    Err(io::Error::other(
        "Live M92 native libraries are unavailable on this platform.",
    ))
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
        let error = prepare_cartridge(&rom, &rom_bytes, false, true, None, None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("R-Type Leo V27"));
    }

    #[test]
    fn m92_requires_an_absolute_host_path() {
        let error = trusted_host(Path::new("m92host.so")).err().unwrap();
        assert!(error.to_string().contains("absolute path"));
    }
}
