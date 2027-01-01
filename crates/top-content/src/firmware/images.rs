// SPDX-License-Identifier: MPL-2.0
//! Where firmware images are read from: loose files at the top level of the
//! BIOS folder, and the members of the ZIP archives beside them.
//!
//! A member is addressed by the archive's path followed by the member's name
//! (`BIOS/set.zip/folder/image.bin`), so a scanner hands out one kind of path
//! and [`open`] accepts it wherever a loose file is accepted. A file that
//! exists at the path always wins over that reading.
//!
//! # Contract
//!
//! 1. [`visit`] reports loose files first, in path order, then members, in
//!    archive path order and directory order within an archive. A scanner that
//!    keeps the first match therefore prefers a loose file.
//! 2. Names never identify an image. The caller chooses by size and content.
//! 3. The work is bounded: [`MAX_ARCHIVES`] archives, the first
//!    [`MAX_MEMBERS`] entries of each, members up to [`MAX_MEMBER_BYTES`], and
//!    only sizes the caller asked for are decoded.
//! 4. An archive inside an archive is not opened, and nothing is written to
//!    disk. Encrypted and damaged members are skipped by a scan.
//! 5. A name that leaves the archive (`..`) or repeats an earlier one is
//!    skipped, so each address names one member.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufReader, Cursor, Read},
    ops::ControlFlow,
    path::{Path, PathBuf},
};

use zip::{ZipReadOptions, read::Config, result::ZipError, unstable::read::ZipIterable};

use top_activity::{Step, small_step};

use crate::ArchiveFormat;

/// The largest member read from an archive. A complete Pippin ROM fits exactly.
pub const MAX_MEMBER_BYTES: u64 = 4 * 1024 * 1024;
/// The entries of one archive's directory that are considered.
pub const MAX_MEMBERS: usize = 4096;
/// The archives of one folder that are considered, in path order.
pub const MAX_ARCHIVES: usize = 256;

/// One image of a scan.
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    pub path: &'a Path,
    pub bytes: &'a [u8],
    /// The image is a member of an archive.
    pub archived: bool,
}

/// An opened image. A member is already decoded.
pub struct ImageFile {
    len: u64,
    reader: Box<dyn Read>,
    /// Ends when the caller has read the image.
    _reading: Step,
}

impl ImageFile {
    /// The size of the whole image in bytes.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.len
    }
}

impl Read for ImageFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buffer)
    }
}

/// Pass every image of `folder` whose size is `wanted` to `each`. Unreadable
/// files, members and archives are skipped, as are subfolders.
///
/// # Errors
/// Reports failure to open the folder.
pub fn visit(
    folder: &Path,
    wanted: impl Fn(u64) -> bool,
    mut each: impl FnMut(Image<'_>),
) -> io::Result<()> {
    let listing = small_step!(Firmware, "List {}", folder.display());
    let mut files: Vec<PathBuf> = fs::read_dir(folder)?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    drop(listing);
    files.sort_unstable();
    let (archives, loose): (Vec<_>, Vec<_>) = files.into_iter().partition(|path| is_zip(path));
    for path in &loose {
        let Ok(size) = size(path) else { continue };
        if wanted(size)
            && let Ok(bytes) = open(path).and_then(|file| read_exact(file, size))
        {
            each(Image {
                path,
                bytes: &bytes,
                archived: false,
            });
        }
    }
    for archive in archives
        .iter()
        .filter(|path| path.is_file())
        .take(MAX_ARCHIVES)
    {
        // A damaged archive still gives the members read before the damage.
        let _ = members(
            archive,
            |_, size| wanted(size),
            |name, bytes| {
                if let Ok(bytes) = bytes {
                    each(Image {
                        path: &archive.join(name),
                        bytes: &bytes,
                        archived: true,
                    });
                }
                ControlFlow::Continue(())
            },
        );
    }
    Ok(())
}

/// The images of `folder` that `identify` recognizes, in [`visit`] order. A
/// folder that cannot be opened has none.
#[must_use]
pub fn scan<T>(
    folder: &Path,
    wanted: impl Fn(u64) -> bool,
    mut identify: impl FnMut(&[u8]) -> Option<T>,
) -> Vec<(T, PathBuf)> {
    let mut found = Vec::new();
    let _ = visit(folder, wanted, |image| {
        if let Some(entry) = identify(image.bytes) {
            found.push((entry, image.path.to_owned()));
        }
    });
    found
}

/// The size in bytes of a loose file or archive member.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file.
pub fn size(path: &Path) -> io::Result<u64> {
    let missing = match fs::metadata(path) {
        Ok(meta) if meta.is_file() => return Ok(meta.len()),
        Ok(_) => return Err(not_a_file()),
        Err(error) => error,
    };
    let Some((archive, wanted)) = locate(path) else {
        return Err(missing);
    };
    let mut found = None;
    members(
        &archive,
        |name, size| {
            if name == wanted {
                found = Some(size);
            }
            false
        },
        |_, _| ControlFlow::Break(()),
    )?;
    found.ok_or_else(missing_member)
}

/// Open a loose file, or decode an archive member into memory.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file.
pub fn open(path: &Path) -> io::Result<ImageFile> {
    let reading = small_step!(Firmware, "Read {}", path.display());
    let missing = match fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            let file = File::open(path)?;
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Err(not_a_file());
            }
            return Ok(ImageFile {
                len: meta.len(),
                reader: Box::new(file),
                _reading: reading,
            });
        }
        Ok(_) => return Err(not_a_file()),
        Err(error) => error,
    };
    let Some((archive, wanted)) = locate(path) else {
        return Err(missing);
    };
    let mut found = None;
    members(
        &archive,
        |name, _| name == wanted,
        |_, bytes| {
            found = Some(bytes);
            ControlFlow::Break(())
        },
    )?;
    let bytes = found.ok_or_else(missing_member)??;
    Ok(ImageFile {
        len: bytes.len() as u64,
        reader: Box::new(Cursor::new(bytes)),
        _reading: reading,
    })
}

/// Read at most `limit` bytes of an image, with the size of the whole image.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file.
pub fn read(path: &Path, limit: u64) -> io::Result<(Vec<u8>, u64)> {
    let file = open(path)?;
    let size = file.size();
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok((bytes, size))
}

/// Read an image that has to be `size` bytes long.
pub(super) fn read_exact(file: ImageFile, size: u64) -> io::Result<Vec<u8>> {
    let wrong_size = || io::Error::other(format!("Expected {size} bytes."));
    if file.size() != size {
        return Err(wrong_size());
    }
    let mut bytes = Vec::new();
    // One byte more shows a file that grew after it was opened.
    file.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(wrong_size());
    }
    Ok(bytes)
}

/// The name to show for an image: the file name, or the archive's file name
/// and the member.
#[must_use]
pub fn label(path: &Path) -> String {
    let file_name = |path: &Path| {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    };
    match locate(path) {
        Some((archive, member)) if !path.exists() => {
            format!("{} / {member}", file_name(&archive))
        }
        _ => file_name(path),
    }
}

fn is_zip(path: &Path) -> bool {
    ArchiveFormat::from_extension(path) == Some(ArchiveFormat::Zip)
}

/// Split the address of an archive member.
fn locate(path: &Path) -> Option<(PathBuf, String)> {
    let archive = path
        .ancestors()
        .skip(1)
        .find(|parent| is_zip(parent) && parent.is_file())?;
    let name = member_name(path.strip_prefix(archive).ok()?.to_str()?)?;
    Some((archive.to_owned(), name))
}

/// A member's name with `/` separators, or `None` when joining it to the
/// archive's path would not stay below that path.
fn member_name(raw: &str) -> Option<String> {
    let parts: Vec<_> = raw
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let safe = !parts.is_empty()
        && parts
            .iter()
            .all(|part| *part != ".." && !part.contains([':', '\0']));
    safe.then(|| parts.join("/"))
}

/// Walk an archive's members, decoding those that `pick` accepts.
fn members(
    archive: &Path,
    mut pick: impl FnMut(&str, u64) -> bool,
    mut each: impl FnMut(&str, io::Result<Vec<u8>>) -> ControlFlow<()>,
) -> io::Result<()> {
    let _reading = small_step!(Firmware, "Look through {}", archive.display());
    let file = BufReader::new(File::open(archive)?);
    let mut zip =
        ZipIterable::try_new(file, Config::default()).map_err(|error| zip_error(&error))?;
    let entries = zip.files().map_err(|error| zip_error(&error))?;
    let mut seen = HashSet::new();
    for _ in 0..MAX_MEMBERS {
        let Some(entry) = entries.next() else { break };
        let entry = entry.map_err(|error| zip_error(&error))?;
        if !entry.is_file() {
            continue;
        }
        let Some(name) = entry.name().ok().and_then(|name| member_name(&name)) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        let size = entry.size();
        if entry.encrypted()
            || size > MAX_MEMBER_BYTES
            // Some decoders buffer the packed stream.
            || entry.compressed_size() > 2 * MAX_MEMBER_BYTES
            || !pick(&name, size)
        {
            continue;
        }
        let bytes = match entry.with_reader(entries.reader_mut(), ZipReadOptions::default()) {
            Ok(mut reader) => decode(&mut reader, size),
            Err(error) => Err(zip_error(&error)),
        };
        if each(&name, bytes).is_break() {
            break;
        }
    }
    Ok(())
}

fn decode(reader: &mut dyn Read, size: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // One byte more bounds a wrong declared size and reaches the CRC check.
    reader.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The archive member's size differs from the archive directory.",
        ));
    }
    Ok(bytes)
}

fn zip_error(error: &ZipError) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("The ZIP archive could not be read: {error}."),
    )
}

fn not_a_file() -> io::Error {
    io::Error::other("Choose a regular file.")
}

fn missing_member() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "The file is not in the archive, or it cannot be read from it.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn archive(path: &Path, members: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in members {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    fn found(folder: &Path, size: u64) -> Vec<(u8, String)> {
        scan(folder, |len| len == size, |bytes| bytes.first().copied())
            .into_iter()
            .map(|(first, path)| (first, label(&path)))
            .collect()
    }

    #[test]
    fn loose_files_come_before_members_and_both_open_by_path() {
        let dir = tempfile::tempdir().unwrap();
        archive(
            &dir.path().join("a set.ZIP"),
            &[
                ("z.bin", &[1; 64]),
                ("sub/a.bin", &[2; 64]),
                ("other.bin", &[3; 65]),
            ],
        );
        fs::write(dir.path().join("loose.bin"), [4; 64]).unwrap();
        fs::write(dir.path().join("broken.zip"), [5; 64]).unwrap();
        assert_eq!(
            found(dir.path(), 64),
            [
                (4, "loose.bin".to_owned()),
                (1, "a set.ZIP / z.bin".to_owned()),
                (2, "a set.ZIP / sub/a.bin".to_owned()),
            ]
        );

        let member = dir.path().join("a set.ZIP/sub/a.bin");
        assert_eq!(size(&member).unwrap(), 64);
        assert_eq!(read(&member, 8).unwrap(), (vec![2; 8], 64));
        assert_eq!(read_exact(open(&member).unwrap(), 64).unwrap(), [2; 64]);
        assert!(read_exact(open(&member).unwrap(), 63).is_err());
        for absent in ["a set.ZIP/absent.bin", "absent.zip/a.bin", "absent.bin"] {
            let path = dir.path().join(absent);
            assert_eq!(size(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
            assert_eq!(
                open(&path).err().unwrap().kind(),
                io::ErrorKind::NotFound,
                "{absent}"
            );
        }
        // Nothing was extracted.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn nested_oversized_escaping_and_surplus_members_are_not_images() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        archive(&inner, &[("image.bin", &[1; 64])]);
        let nested = fs::read(&inner).unwrap();
        fs::remove_file(&inner).unwrap();
        let large = vec![2; usize::try_from(MAX_MEMBER_BYTES).unwrap() + 1];
        archive(
            &dir.path().join("set.zip"),
            &[
                ("inner.zip", &nested),
                ("large.bin", &large),
                ("../escape.bin", &[3; 64]),
                ("ok.bin", &[4; 64]),
            ],
        );
        assert_eq!(found(dir.path(), 64), [(4, "set.zip / ok.bin".to_owned())]);
        assert!(found(dir.path(), MAX_MEMBER_BYTES + 1).is_empty());

        let names: Vec<_> = (0..=MAX_MEMBERS).map(|i| format!("{i}.bin")).collect();
        let many: Vec<_> = names
            .iter()
            .map(|name| (name.as_str(), &[5; 16][..]))
            .collect();
        archive(&dir.path().join("many.zip"), &many);
        assert_eq!(found(dir.path(), 16).len(), MAX_MEMBERS);
    }

    #[test]
    fn a_member_name_stays_below_its_archive() {
        assert_eq!(member_name("./a\\b//c.bin").as_deref(), Some("a/b/c.bin"));
        assert_eq!(member_name("/abs.bin").as_deref(), Some("abs.bin"));
        for unsafe_name in ["", ".", "a/../b", "c:/x"] {
            assert_eq!(member_name(unsafe_name), None, "{unsafe_name}");
        }
    }
}
