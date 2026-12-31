// SPDX-License-Identifier: MPL-2.0
//! Reads a patch file from disk, or the one patch inside a ZIP or 7z. Patches
//! are usually shared as an archive that holds the patch and a text about it.
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, BufReader, Read, Seek as _},
    path::Path,
};

use zip::{ZipReadOptions, read::Config, unstable::read::ZipIterable};

use crate::{ArchiveFormat, MAX_ARCHIVE_ENTRIES, archive, patch::MAX_OUTPUT_BYTES};

const EXTENSIONS: [&str; 6] = ["ips", "bps", "ups", "xdelta", "xdelta3", "vcdiff"];

/// Some ZIP decoders read all packed bytes before they give the first result.
const MAX_PACKED: u64 = 2 * MAX_OUTPUT_BYTES as u64;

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
/// Returns an I/O error, or refuses a patch that is too large and a ZIP or 7z
/// that cannot be read or does not hold exactly one patch.
pub fn read(path: &Path) -> io::Result<PatchFile> {
    let mut file = File::open(path)?;
    let mut head = Vec::new();
    Read::by_ref(&mut file).take(6).read_to_end(&mut head)?;
    file.rewind()?;
    match ArchiveFormat::from_prefix(&head) {
        Some(ArchiveFormat::Zip) => return read_zip(file),
        Some(ArchiveFormat::SevenZip) => return read_7z(file),
        _ => {}
    }
    Ok(PatchFile {
        title: title(path),
        bytes: read_bounded(file)?,
    })
}

/// `ZipArchive` would keep only one of several members with the same name, and
/// reserve memory for as many members as the file claims to have.
fn read_zip(file: File) -> io::Result<PatchFile> {
    let mut zip = ZipIterable::try_new(BufReader::new(file), Config::default())?;
    let entries = zip.files()?;
    if entries.len() > MAX_ARCHIVE_ENTRIES {
        return Err(refused("The ZIP holds too many files."));
    }
    let mut found = None;
    for entry in entries.by_ref() {
        let entry = entry?;
        let patch = entry.is_file() && entry.name().is_ok_and(|name| is_patch(&name));
        if patch && found.replace(entry).is_some() {
            return Err(refused(
                "The ZIP holds more than one patch. Unpack it and choose one.",
            ));
        }
    }
    let entry = found.ok_or_else(|| refused("The ZIP holds no patch."))?;
    if entry.size() > MAX_OUTPUT_BYTES as u64 || entry.compressed_size() > MAX_PACKED {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let title = title(Path::new(&*entry.name()?));
    let entry = entry.with_reader(entries.reader_mut(), ZipReadOptions::default())?;
    Ok(PatchFile {
        title,
        bytes: read_bounded(entry)?,
    })
}

fn read_7z(file: File) -> io::Result<PatchFile> {
    let mut found = None;
    archive::read_7z_member(
        file,
        |entries| {
            if entries.len() > MAX_ARCHIVE_ENTRIES {
                return Err(refused("The 7z holds too many files."));
            }
            let mut patches = (0..entries.len())
                .filter(|&i| archive::has_data(&entries[i]) && is_patch(entries[i].name()));
            let index = patches
                .next()
                .ok_or_else(|| refused("The 7z holds no patch."))?;
            if patches.next().is_some() {
                return Err(refused(
                    "The 7z holds more than one patch. Unpack it and choose one.",
                ));
            }
            if entries[index].size() > MAX_OUTPUT_BYTES as u64 {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            Ok(index)
        },
        MAX_PACKED,
        |name, reader| {
            found = Some(PatchFile {
                title: title(Path::new(name)),
                bytes: read_bounded(reader)?,
            });
            Ok(())
        },
    )?;
    found.ok_or_else(|| refused("The 7z holds no patch."))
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

    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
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

    /// One solid block holds every member.
    fn write_7z(members: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
        let file = tempfile::Builder::new().suffix(".7z").tempfile().unwrap();
        let mut writer = ArchiveWriter::new(file.reopen().unwrap()).unwrap();
        writer
            .push_archive_entries(
                members
                    .iter()
                    .map(|(name, _)| ArchiveEntry::new_file(name))
                    .collect(),
                members
                    .iter()
                    .map(|&(_, bytes)| SourceReader::new(bytes))
                    .collect(),
            )
            .unwrap();
        writer.finish().unwrap();
        file
    }

    #[test]
    fn the_only_patch_of_a_7z_is_found_behind_other_members() {
        let packed = write_7z(&[
            ("readme.txt", b"text"),
            ("__MACOSX/font/._Better font.IPS", b"attributes"),
            ("font/Better font.IPS", b"PATCHEOF"),
            ("notes.txt", b"more text"),
        ]);
        assert_eq!(
            read(packed.path()).unwrap(),
            PatchFile {
                title: "Better font".into(),
                bytes: b"PATCHEOF".to_vec()
            }
        );
    }

    #[test]
    fn a_7z_without_one_clear_patch_is_refused() {
        for (members, message) in [
            (&[("readme.txt", b"text".as_slice())][..], "no patch"),
            (
                &[
                    ("a.ips", b"PATCHEOF".as_slice()),
                    ("a.ips", b"PATCH...EOF".as_slice()),
                ][..],
                "more than one patch",
            ),
        ] {
            let error = read(write_7z(members).path()).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
    }

    #[test]
    fn a_7z_that_unpacks_too_much_before_its_patch_is_refused() {
        let packed = write_7z(&[("a.bin", &[0; 64]), ("b.ips", b"PATCHEOF")]);
        let error = archive::read_7z_member(
            packed.reopen().unwrap(),
            |entries| Ok(entries.len() - 1),
            71,
            |_, _| Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn a_damaged_7z_is_refused() {
        let packed = write_7z(&[("a.ips", b"PATCHEOF")]);
        let bytes = fs::read(packed.path()).unwrap();
        fs::write(packed.path(), &bytes[..bytes.len() - 8]).unwrap();
        assert!(read(packed.path()).is_err());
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

    /// Write `value` into the last ZIP record that starts with `signature`.
    fn edit(zip: &tempfile::NamedTempFile, signature: &[u8], at: usize, value: &[u8]) {
        let mut bytes = fs::read(zip.path()).unwrap();
        let start = bytes
            .windows(signature.len())
            .rposition(|window| window == signature)
            .unwrap();
        bytes[start + at..][..value.len()].copy_from_slice(value);
        fs::write(zip.path(), bytes).unwrap();
    }

    #[test]
    fn two_patches_of_one_name_are_two_patches() {
        let zip = write(&[("a.ips", b"PATCHEOF"), ("b.ips", b"PATCH...EOF")]);
        // The name follows the 46 bytes of a directory record.
        edit(&zip, b"PK\x01\x02", 46, b"a");
        let error = read(zip.path()).unwrap_err();
        assert!(error.to_string().contains("more than one patch"), "{error}");
    }

    #[test]
    fn a_false_number_of_members_is_refused_before_memory_is_reserved() {
        let zip = write(&[("a.ips", &[0; 4096])]);
        edit(&zip, b"PK\x05\x06", 8, &[0xe8, 3, 0xe8, 3]);
        let error = read(zip.path()).unwrap_err();
        assert!(error.to_string().contains("more entries"), "{error}");
    }

    #[test]
    fn a_member_that_claims_too_much_is_refused_before_it_is_read() {
        // The packed and the unpacked size of a directory record.
        for at in [20, 24] {
            let zip = write(&[("a.ips", b"PATCHEOF")]);
            edit(&zip, b"PK\x01\x02", at, &0x7fff_0000_u32.to_le_bytes());
            let error = read(zip.path()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::FileTooLarge, "field {at}");
        }
    }
}
