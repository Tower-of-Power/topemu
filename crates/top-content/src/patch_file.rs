// SPDX-License-Identifier: MPL-2.0
//! Reads a patch file from disk, or the one patch inside a ZIP. Patches are
//! usually shared as a ZIP that holds the patch and a text about it.
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, BufReader, Read, Seek as _},
    path::Path,
};

use zip::ZipArchive;

use crate::{ArchiveFormat, MAX_ARCHIVE_ENTRIES, patch::MAX_OUTPUT_BYTES};

const EXTENSIONS: [&str; 6] = ["ips", "bps", "ups", "xdelta", "xdelta3", "vcdiff"];

/// The bytes of a patch and its name without the extension.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchFile {
    pub title: String,
    pub bytes: Vec<u8>,
}

/// Read a patch no larger than the largest image one may produce. Its format
/// is not checked.
///
/// # Errors
/// Returns an I/O error, or refuses a patch that is too large and a ZIP that
/// cannot be read or does not hold exactly one patch.
pub fn read(path: &Path) -> io::Result<PatchFile> {
    let mut file = File::open(path)?;
    let mut head = Vec::new();
    Read::by_ref(&mut file).take(6).read_to_end(&mut head)?;
    file.rewind()?;
    if ArchiveFormat::from_prefix(&head) == Some(ArchiveFormat::Zip) {
        return read_zip(file);
    }
    Ok(PatchFile {
        title: title(path),
        bytes: read_bounded(file)?,
    })
}

fn read_zip(file: File) -> io::Result<PatchFile> {
    let mut zip = ZipArchive::new(BufReader::new(file))?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(refused("The ZIP holds too many files."));
    }
    let mut found = None;
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index)?;
        let patch = entry.is_file() && entry.name().is_ok_and(|name| is_patch(&name));
        if patch && found.replace(index).is_some() {
            return Err(refused(
                "The ZIP holds more than one patch. Unpack it and choose one.",
            ));
        }
    }
    let index = found.ok_or_else(|| refused("The ZIP holds no patch."))?;
    let entry = zip.by_index(index)?;
    let title = title(Path::new(&*entry.name()?));
    Ok(PatchFile {
        title,
        bytes: read_bounded(entry)?,
    })
}

/// macOS adds a `._` file of the same name for each one it packs.
fn is_patch(name: &str) -> bool {
    let path = Path::new(name);
    path.extension()
        .is_some_and(|found| EXTENSIONS.iter().any(|ext| found.eq_ignore_ascii_case(ext)))
        && !path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"._"))
}

fn title(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_else(|| OsStr::new(""))
        .to_string_lossy()
        .into_owned()
}

fn read_bounded(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_OUTPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_OUTPUT_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

fn refused(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write as _};

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    fn write(members: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
        let file = tempfile::Builder::new().suffix(".zip").tempfile().unwrap();
        let mut zip = ZipWriter::new(file.reopen().unwrap());
        for (name, bytes) in members {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        file
    }

    #[test]
    fn a_loose_patch_is_named_by_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Better font v1.0.ips");
        fs::write(&path, b"PATCHEOF").unwrap();
        assert_eq!(
            read(&path).unwrap(),
            PatchFile {
                title: "Better font v1.0".into(),
                bytes: b"PATCHEOF".to_vec()
            }
        );
    }

    #[test]
    fn the_only_patch_of_a_zip_is_found() {
        let zip = write(&[
            ("readme.txt", b"text"),
            ("__MACOSX/font/._Better font.IPS", b"attributes"),
            ("font/Better font.IPS", b"PATCHEOF"),
        ]);
        assert_eq!(
            read(zip.path()).unwrap(),
            PatchFile {
                title: "Better font".into(),
                bytes: b"PATCHEOF".to_vec()
            }
        );
    }

    #[test]
    fn a_zip_without_one_clear_patch_is_refused() {
        for (members, message) in [
            (&[("readme.txt", b"text".as_slice())][..], "no patch"),
            (
                &[
                    ("a.ips", b"PATCHEOF".as_slice()),
                    ("b.bps", b"BPS1".as_slice()),
                ][..],
                "more than one patch",
            ),
        ] {
            let error = read(write(members).path()).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
    }
}
