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
//! 1. [`visit`] reports the files of this disk before those that are only in
//!    the cloud. In each group loose files come first, in path order, then
//!    members, in archive path order and directory order within an archive. A
//!    scanner that keeps the first match therefore downloads nothing that it
//!    has here, and else prefers a loose file.
//! 2. Names never identify an image. The caller chooses by size and content.
//! 3. The work is bounded: [`MAX_ARCHIVES`] archives, the first
//!    [`MAX_MEMBERS`] entries of each, members up to [`MAX_MEMBER_BYTES`], and
//!    only sizes the caller asked for are decoded.
//! 4. An archive inside an archive is not opened, and nothing is written to
//!    disk. Encrypted and damaged members are skipped by a scan.
//! 5. A name that leaves the archive (`..`) or repeats an earlier one is
//!    skipped, so each address names one member.
//! 6. A scan identifies an unchanged file without opening it: its digests come
//!    from [`super::identity`], and [`Image::bytes`] reads the file only for a
//!    caller that asks. [`open`] and [`read`] always give the file's own bytes,
//!    and compare them with the digests when all of them are read.

use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, Cursor, Read},
    ops::ControlFlow,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use zip::{ZipReadOptions, read::Config, result::ZipError, unstable::read::ZipIterable};

use top_activity::small_step;

use super::identity::{self, Activity, Identity, Source};
use crate::ArchiveFormat;

/// The largest member read from an archive. A complete Pippin ROM fits exactly.
pub const MAX_MEMBER_BYTES: u64 = 4 * 1024 * 1024;
/// The entries of one archive's directory that are considered.
pub const MAX_MEMBERS: usize = 4096;
/// The archives of one folder that are considered, in [`visit`] order.
pub const MAX_ARCHIVES: usize = 256;
/// The decoded members that a scan keeps while it visits one archive, so that
/// a caller that wants their bytes does not decode them a second time.
const MAX_KEPT_BYTES: usize = 16 * 1024 * 1024;

/// One image of a scan.
#[derive(Debug)]
pub struct Image<'a> {
    pub path: &'a Path,
    pub identity: Identity,
    /// The image is a member of an archive.
    pub archived: bool,
    source: &'a Source,
    body: OnceCell<Vec<u8>>,
}

impl Image<'_> {
    /// The content of the image, read when it is first asked for. `None` if
    /// the file cannot be read now, or is no longer what it was.
    #[must_use]
    pub fn bytes(&self) -> Option<&[u8]> {
        if self.body.get().is_none() {
            let bytes = read_whole(self.path, &self.source.path, self.identity.size).ok()?;
            let identity = Identity::of(&bytes);
            if identity != self.identity {
                learn(self.path, self.source, Some(identity));
                return None;
            }
            let _ = self.body.set(bytes);
        }
        self.body.get().map(Vec::as_slice)
    }

    /// What `derive` says of the content. The answer is kept with the digests,
    /// so `key` names the question completely: a changed question needs
    /// another key.
    #[must_use]
    pub fn fact(&self, key: &str, derive: impl FnOnce(&[u8]) -> String) -> Option<String> {
        let stamp = self.source.stamp;
        identity::fact(self.path, stamp, key).or_else(|| {
            let fact = derive(self.bytes()?);
            identity::learn_fact(self.path, stamp, key, &fact);
            Some(fact)
        })
    }
}

/// An opened image. A member is already decoded.
pub struct ImageFile {
    len: u64,
    reader: Box<dyn Read>,
    /// The bytes of a loose file arrive while the caller reads.
    _reading: Option<identity::Opening>,
    check: Option<Check>,
}

/// Compares an image with its kept digest once all of it was read.
struct Check {
    /// The loose file, or the archive of a member.
    file: PathBuf,
    kept: [u8; 32],
    left: u64,
    hasher: Sha256,
}

impl Check {
    fn new(path: &Path, source: &Source) -> Option<Self> {
        let kept = identity::known(path, source.stamp)??;
        Some(Self {
            file: source.path.clone(),
            kept: kept.sha256,
            left: kept.size,
            hasher: Sha256::new(),
        })
    }

    fn read(&mut self, bytes: &[u8]) {
        if self.left == 0 {
            return;
        }
        self.hasher.update(bytes);
        self.left = self.left.saturating_sub(bytes.len() as u64);
        if self.left == 0 && self.hasher.finalize_reset()[..] != self.kept {
            identity::replaced(&self.file);
        }
    }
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
        let count = self.reader.read(buffer)?;
        if let Some(check) = &mut self.check {
            check.read(&buffer[..count]);
        }
        Ok(count)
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
    mut each: impl FnMut(&Image<'_>),
) -> io::Result<()> {
    let _search = identity::begin(Activity::Search(folder));
    let mut archives = 0;
    for file in &list(folder)? {
        if !is_zip(&file.path) {
            if wanted(file.len) {
                visit_loose(file, &mut each);
            }
        } else if archives < MAX_ARCHIVES {
            archives += 1;
            visit_archive(file, &wanted, &mut each);
        }
    }
    Ok(())
}

/// The files of `folder`, in [`visit`] order.
fn list(folder: &Path) -> io::Result<Vec<Source>> {
    if let Some(files) = identity::listed(folder) {
        return Ok(files);
    }
    let _listing = small_step!(Firmware, "List {}", folder.display());
    let mut files: Vec<_> = fs::read_dir(folder)?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            // The directory knows more of a cloud file than the file itself.
            let meta = entry
                .metadata()
                .ok()
                .filter(|meta| !meta.is_symlink())
                .or_else(|| fs::metadata(&path).ok())?;
            meta.is_file().then(|| Source::new(path, &meta))
        })
        .collect();
    files.sort_by_cached_key(|file| (file.cloud, is_zip(&file.path), file.path.clone()));
    identity::keep_listed(folder, &files);
    Ok(files)
}

fn visit_loose(file: &Source, each: &mut impl FnMut(&Image<'_>)) {
    let (identity, body) = match identity::known(&file.path, file.stamp) {
        Some(Some(identity)) => {
            identity::trust(file);
            (identity, OnceCell::new())
        }
        Some(None) => return,
        None => {
            let Ok(bytes) = read_whole(&file.path, &file.path, file.len) else {
                return;
            };
            let identity = Identity::of(&bytes);
            learn(&file.path, file, Some(identity));
            (identity, OnceCell::from(bytes))
        }
    };
    each(&Image {
        path: &file.path,
        identity,
        archived: false,
        source: file,
        body,
    });
}

fn visit_archive(
    archive: &Source,
    wanted: &impl Fn(u64) -> bool,
    each: &mut impl FnMut(&Image<'_>),
) {
    let known = |name: &str| identity::known(&archive.path.join(name), archive.stamp);
    let mut listing = identity::members(&archive.path, archive.stamp);
    let complete = listing.as_ref().is_some_and(|members| {
        members
            .iter()
            .all(|(name, size)| !wanted(*size) || known(name).is_some())
    });
    if complete {
        // Even without a wanted size: other content has another directory.
        identity::trust(archive);
    }
    let mut read = HashMap::new();
    if !complete && identity::may_read(&archive.path, archive.cloud) {
        let mut listed = Vec::new();
        let mut kept = 0;
        let mut failed = false;
        let mut trusted = false;
        // A damaged archive still gives the members read before the damage.
        let result = members(
            archive,
            |name, size| {
                listed.push((name.to_owned(), size));
                let is_known = wanted(size) && known(name).is_some();
                trusted |= is_known;
                wanted(size) && !is_known
            },
            |name, bytes| {
                let identity = match &bytes {
                    Ok(bytes) => Some(Identity::of(bytes)),
                    Err(error) if is_damage(error) => None,
                    Err(_) => {
                        failed = true;
                        return ControlFlow::Continue(());
                    }
                };
                learn(&archive.path.join(name), archive, identity);
                let body = OnceCell::new();
                if let Ok(bytes) = bytes
                    && kept + bytes.len() <= MAX_KEPT_BYTES
                {
                    kept += bytes.len();
                    let _ = body.set(bytes);
                }
                read.insert(name.to_owned(), (identity, body));
                ControlFlow::Continue(())
            },
        );
        if result.is_ok() || result.as_ref().is_err_and(is_damage) {
            learn_members(archive, &listed);
            listing = Some(listed);
        } else {
            failed = true;
            listing = listing.or(Some(listed));
        }
        if trusted {
            identity::trust_in_part(archive);
        }
        if failed {
            identity::cannot_read(&archive.path);
        }
    }
    for (name, size) in listing.into_iter().flatten() {
        if !wanted(size) {
            continue;
        }
        let (identity, body) = read
            .remove(&name)
            .unwrap_or_else(|| (known(&name).flatten(), OnceCell::new()));
        if let Some(identity) = identity {
            each(&Image {
                path: &archive.path.join(&name),
                identity,
                archived: true,
                source: archive,
                body,
            });
        }
    }
}

/// Keep what was read of an image, unless its file changed meanwhile.
fn learn(path: &Path, source: &Source, identity: Option<Identity>) {
    if source.is_unchanged() {
        identity::learn(path, source.stamp, identity);
    }
}

fn learn_members(archive: &Source, members: &[(String, u64)]) {
    if archive.is_unchanged() {
        identity::learn_members(&archive.path, archive.stamp, members.to_vec());
    }
}

/// The images of `folder` that `identify` recognizes, in [`visit`] order. A
/// folder that cannot be opened has none.
#[must_use]
pub fn scan<T>(
    folder: &Path,
    wanted: impl Fn(u64) -> bool,
    mut identify: impl FnMut(&Image<'_>) -> Option<T>,
) -> Vec<(T, PathBuf)> {
    let mut found = Vec::new();
    let _ = visit(folder, wanted, |image| {
        if let Some(entry) = identify(image) {
            found.push((entry, image.path.to_owned()));
        }
    });
    found
}

/// The file that holds an image, and the member's name if it is an archive.
fn source(path: &Path) -> io::Result<(Source, Option<String>)> {
    let missing = match fs::metadata(path) {
        Ok(meta) if meta.is_file() => return Ok((Source::new(path.to_owned(), &meta), None)),
        Ok(_) => return Err(not_a_file()),
        Err(error) => error,
    };
    let Some((archive, member)) = locate(path) else {
        return Err(missing);
    };
    let meta = fs::metadata(&archive)?;
    Ok((Source::new(archive, &meta), Some(member)))
}

/// The size in bytes of a loose file or archive member.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file.
pub fn size(path: &Path) -> io::Result<u64> {
    let (source, member) = source(path)?;
    let Some(member) = member else {
        return Ok(source.len);
    };
    let listing = if let Some(listing) = identity::members(&source.path, source.stamp) {
        identity::trust(&source);
        listing
    } else {
        ask(&source)?;
        let mut listed = Vec::new();
        let result = members(
            &source,
            |name, size| {
                listed.push((name.to_owned(), size));
                false
            },
            |_, _| ControlFlow::Break(()),
        );
        if result.is_ok() || result.as_ref().is_err_and(is_damage) {
            learn_members(&source, &listed);
        }
        result?;
        listed
    };
    listing
        .into_iter()
        .find_map(|(name, size)| (name == member).then_some(size))
        .ok_or_else(missing_member)
}

/// The size and digests of a loose file or archive member, without opening it
/// if it was read before. Nothing limits what this reads: check [`size`] first.
///
/// This answers what an image is. It does not verify bytes that are loaded.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file.
pub fn identify(path: &Path) -> io::Result<Identity> {
    let (source, _) = source(path)?;
    if let Some(known) = identity::known(path, source.stamp) {
        identity::trust(&source);
        return known.ok_or_else(missing_member);
    }
    let bytes = read_whole(path, &source.path, size(path)?)?;
    let identity = Identity::of(&bytes);
    learn(path, &source, Some(identity));
    Ok(identity)
}

/// [`identify`] for an image that has to be `wanted` bytes long.
///
/// # Errors
/// Reports another size, and the errors of [`identify`].
pub fn identify_sized(path: &Path, wanted: u64) -> io::Result<Identity> {
    if size(path)? == wanted {
        identify(path)
    } else {
        Err(wrong_size(wanted))
    }
}

/// [`Image::fact`] for a loose file or archive member.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file.
pub fn fact(path: &Path, key: &str, derive: impl FnOnce(&[u8]) -> String) -> io::Result<String> {
    let (source, _) = source(path)?;
    if let Some(fact) = identity::fact(path, source.stamp, key) {
        identity::trust(&source);
        return Ok(fact);
    }
    let bytes = read_whole(path, &source.path, size(path)?)?;
    learn(path, &source, Some(Identity::of(&bytes)));
    let fact = derive(&bytes);
    identity::learn_fact(path, source.stamp, key, &fact);
    Ok(fact)
}

/// Ask whether the work of this thread may read `source` now.
fn ask(source: &Source) -> io::Result<()> {
    if identity::may_read(&source.path, source.cloud) {
        Ok(())
    } else {
        Err(identity::not_read_yet(source.cloud))
    }
}

/// Read an image of `size` bytes to identify it. `file` is its own path or
/// that of its archive.
fn read_whole(path: &Path, file: &Path, size: u64) -> io::Result<Vec<u8>> {
    open(path)
        .and_then(|image| read_exact(image, size))
        .inspect_err(|error| {
            if error.kind() != io::ErrorKind::WouldBlock {
                identity::cannot_read(file);
            }
        })
}

/// Open a loose file, or decode an archive member into memory.
///
/// # Errors
/// Reports a missing or unreadable image, or a path that is not a file. Inside
/// [`identity::Gradual`], also a file that is left for a later round.
pub fn open(path: &Path) -> io::Result<ImageFile> {
    let (source, member) = source(path)?;
    if !identity::may_load(path, source.stamp) {
        ask(&source)?;
    }
    let check = Check::new(path, &source);
    let Some(member) = member else {
        let reading = identity::opening(path, source.cloud);
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(not_a_file());
        }
        return Ok(ImageFile {
            len: meta.len(),
            reader: Box::new(file),
            _reading: Some(reading),
            check,
        });
    };
    let mut found = None;
    let bytes = members(
        &source,
        |name, _| name == member,
        |_, bytes| {
            found = Some(bytes);
            ControlFlow::Break(())
        },
    )
    .and_then(|()| found.unwrap_or_else(|| Err(missing_member())))
    .inspect_err(|error| {
        // Kept digests promised this member, so the archive is another one.
        if check.is_some() && is_damage(error) {
            identity::replaced(&source.path);
        }
    })?;
    Ok(ImageFile {
        len: bytes.len() as u64,
        reader: Box::new(Cursor::new(bytes)),
        _reading: None,
        check,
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
    if file.size() != size {
        return Err(wrong_size(size));
    }
    let mut bytes = Vec::new();
    // One byte more shows a file that grew after it was opened.
    file.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(wrong_size(size));
    }
    Ok(bytes)
}

fn wrong_size(wanted: u64) -> io::Error {
    io::Error::other(format!("Expected {wanted} bytes."))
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
    archive: &Source,
    mut pick: impl FnMut(&str, u64) -> bool,
    mut each: impl FnMut(&str, io::Result<Vec<u8>>) -> ControlFlow<()>,
) -> io::Result<()> {
    let _reading = identity::opening(&archive.path, archive.cloud);
    let file = BufReader::new(File::open(&archive.path)?);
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

/// Whether the content of a file is at fault, not the access to it.
fn is_damage(error: &io::Error) -> bool {
    error.raw_os_error().is_none()
}

fn zip_error(error: &ZipError) -> io::Error {
    if let ZipError::Io(error) = error
        && let Some(code) = error.raw_os_error()
    {
        return io::Error::from_raw_os_error(code);
    }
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
    use super::{
        identity::{Gradual, Limit, Watch},
        *,
    };
    use std::{
        io::Write as _,
        time::{Duration, SystemTime},
    };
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
        scan(
            folder,
            |len| len == size,
            |image| image.bytes()?.first().copied(),
        )
        .into_iter()
        .map(|(first, path)| (first, label(&path)))
        .collect()
    }

    /// The SHA-1 digests of the images of 64 bytes.
    fn digests(folder: &Path) -> Vec<[u8; 20]> {
        scan(folder, |len| len == 64, |image| Some(image.identity.sha1))
            .into_iter()
            .map(|(sha1, _)| sha1)
            .collect()
    }

    fn sha1(byte: u8) -> [u8; 20] {
        Identity::of(&[byte; 64]).sha1
    }

    /// Give a file a modification time `hours` ago, as a file that nobody
    /// writes now.
    fn age(path: &Path, hours: u64) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600 * hours))
            .unwrap();
    }

    #[test]
    fn an_unchanged_file_is_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let (loose, set) = (dir.path().join("a.bin"), dir.path().join("set.zip"));
        fs::write(&loose, [1; 64]).unwrap();
        archive(&set, &[("x.bin", &[2; 64]), ("y.bin", &[3; 64])]);
        age(&loose, 5);
        age(&set, 5);
        let watch = Watch::new(dir.path());
        for _ in 0..3 {
            assert_eq!(digests(dir.path()), [sha1(1), sha1(2), sha1(3)]);
            assert_eq!(identify(&set.join("y.bin")).unwrap().sha1, sha1(3));
            assert_eq!(size(&set.join("x.bin")).unwrap(), 64);
        }
        assert_eq!(watch.take(), [loose.clone(), set.clone()]);

        // Another time, another size and a deleted file are all noticed.
        fs::write(&loose, [4; 64]).unwrap();
        age(&loose, 4);
        assert_eq!(digests(dir.path()), [sha1(4), sha1(2), sha1(3)]);
        assert_eq!(identify(&loose).unwrap().sha1, sha1(4));
        assert_eq!(watch.take(), [loose.as_path()]);
        fs::write(&loose, [4; 65]).unwrap();
        age(&loose, 4);
        assert_eq!(digests(dir.path()), [sha1(2), sha1(3)]);
        assert_eq!(identify(&loose).unwrap(), Identity::of(&[4; 65]));
        assert_eq!(watch.take(), [loose.as_path()]);
        fs::remove_file(&loose).unwrap();
        assert_eq!(
            identify(&loose).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn a_file_written_just_now_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        for byte in 1..4 {
            fs::write(&path, [byte; 64]).unwrap();
            assert_eq!(digests(dir.path()), [sha1(byte)]);
            assert_eq!(identify(&path).unwrap().sha1, sha1(byte));
        }
    }

    #[test]
    fn the_bytes_and_facts_of_a_known_file_are_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        fs::write(&path, [1; 64]).unwrap();
        age(&path, 5);
        assert_eq!(digests(dir.path()), [sha1(1)]);
        let first = |bytes: &[u8]| bytes[0].to_string();
        let facts = || {
            scan(
                dir.path(),
                |len| len == 64,
                |image| image.fact("first", first),
            )
            .into_iter()
            .map(|(fact, _)| fact)
            .collect::<Vec<_>>()
        };
        let watch = Watch::new(dir.path());
        assert_eq!(facts(), ["1"]);
        assert_eq!(facts(), ["1"]);
        assert_eq!(fact(&path, "first", first).unwrap(), "1");
        assert_eq!(watch.take(), [path.as_path()]);

        // The same size and time with other content: no scan can see it, but
        // whoever asks for the bytes does not get them for the old digests.
        let meta = fs::metadata(&path).unwrap();
        fs::write(&path, [2; 64]).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(meta.modified().unwrap())
            .unwrap();
        assert!(found(dir.path(), 64).is_empty());
        assert_eq!(found(dir.path(), 64), [(2, "a.bin".to_owned())]);
        assert_eq!(read(&path, 1).unwrap(), (vec![2], 64));
    }

    /// Write other content of the same size, with the same modification time.
    fn replace(path: &Path, write: impl FnOnce()) {
        let before = fs::metadata(path).unwrap();
        write();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        assert_eq!(fs::metadata(path).unwrap().len(), before.len());
    }

    #[test]
    fn a_replacement_with_the_same_size_and_time_is_found_at_the_second_look() {
        identity::replace_cloud_test(in_cloud);
        let dir = tempfile::tempdir().unwrap();
        let path = |name| dir.path().join(name);
        let (loose, set, cloud) = (path("a.bin"), path("set.zip"), path("b.cloud"));
        fs::write(&loose, [1; 64]).unwrap();
        archive(&set, &[("x.bin", &[2; 64])]);
        fs::write(&cloud, [3; 64]).unwrap();
        for file in [&loose, &set, &cloud] {
            age(file, 5);
        }
        assert_eq!(digests(dir.path()), [sha1(1), sha1(2), sha1(3)]);
        replace(&loose, || fs::write(&loose, [4; 64]).unwrap());
        replace(&set, || archive(&set, &[("x.bin", &[5; 64])]));
        let watch = Watch::new(dir.path());
        let look = |byte| {
            identity::local_first(|| digests(dir.path()), |found| found.contains(&sha1(byte)))
        };

        // What is known already is enough: nothing is opened.
        assert_eq!(look(3), [sha1(1), sha1(2), sha1(3)]);
        assert!(watch.take().is_empty());
        // It is not: each local file is read once, and the cloud is left alone.
        assert_eq!(look(4), [sha1(4), sha1(5), sha1(3)]);
        assert_eq!(watch.take(), [loose.clone(), set.clone()]);
        assert_eq!(look(5), [sha1(4), sha1(5), sha1(3)]);
        assert!(watch.take().is_empty());
        // Missing is said only after such a look.
        assert!(!look(6).contains(&sha1(6)));
        assert_eq!(watch.take(), [loose, set]);

        // A new check that the player asks for forgets the whole folder.
        identity::forget(dir.path());
        assert_eq!(digests(dir.path()).len(), 3);
        assert_eq!(watch.take().len(), 3);
    }

    #[test]
    fn a_launch_that_reads_other_content_looks_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("a.bin"), dir.path().join("b.bin"));
        fs::write(&old, [1; 64]).unwrap();
        fs::write(&new, [2; 64]).unwrap();
        age(&old, 5);
        age(&new, 5);
        assert_eq!(digests(dir.path()), [sha1(1), sha1(2)]);
        replace(&old, || fs::write(&old, [3; 64]).unwrap());
        replace(&new, || fs::write(&new, [1; 64]).unwrap());

        // The search trusts the digest of `a.bin`, and the load verifies it.
        let launch = || {
            let wanted = |image: &Image<'_>| (image.identity.sha1 == sha1(1)).then_some(());
            let found = identity::local_first(
                || scan(dir.path(), |len| len == 64, wanted),
                |found| !found.is_empty(),
            );
            let path = found.into_iter().next().ok_or_else(missing_member)?.1;
            let bytes = read_exact(open(&path)?, 64)?;
            if Identity::of(&bytes).sha1 == sha1(1) {
                Ok(path)
            } else {
                Err(missing_member())
            }
        };
        assert_eq!(identity::second_look(launch).unwrap(), new);
    }

    #[test]
    fn a_member_known_from_an_older_archive_is_read_again_too() {
        let dir = tempfile::tempdir().unwrap();
        let set = dir.path().join("set.zip");
        archive(&set, &[("x.bin", &[1; 64]), ("y.bin", &[2; 65])]);
        age(&set, 5);
        // Only the member of 64 bytes is known.
        assert_eq!(digests(dir.path()), [sha1(1)]);
        replace(&set, || {
            archive(&set, &[("x.bin", &[3; 64]), ("y.bin", &[4; 65])]);
        });
        let all = || {
            scan(
                dir.path(),
                |len| len >= 64,
                |image| Some(image.identity.sha1),
            )
        };
        let found = identity::local_first(all, |found| found[0].0 == sha1(3));
        assert_eq!(found[0].0, sha1(3));
    }

    #[test]
    fn a_damaged_archive_is_not_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.zip");
        fs::write(&path, [5; 64]).unwrap();
        age(&path, 5);
        let watch = Watch::new(dir.path());
        assert!(found(dir.path(), 64).is_empty());
        assert!(found(dir.path(), 64).is_empty());
        assert_eq!(watch.take(), [path]);
    }

    /// A file of this name is only in the cloud, for the tests of this crate.
    fn in_cloud(path: &Path, _: &fs::Metadata) -> bool {
        path.extension()
            .is_some_and(|extension| extension == "cloud")
    }

    #[test]
    fn a_cloud_only_file_is_found_without_opening_it_and_read_last() {
        identity::replace_cloud_test(in_cloud);
        let dir = tempfile::tempdir().unwrap();
        let (cloud, local) = (dir.path().join("a.cloud"), dir.path().join("b.bin"));
        fs::write(&cloud, [1; 64]).unwrap();
        fs::write(&local, [2; 64]).unwrap();
        age(&cloud, 5);
        age(&local, 5);
        let watch = Watch::new(dir.path());
        let mut gradual = Gradual::default();
        let unread = |gradual: &Gradual| -> Vec<_> {
            gradual
                .unread()
                .map(|(path, cloud)| (path.to_owned(), cloud))
                .collect()
        };

        assert!(
            gradual
                .round(Limit::Known, || digests(dir.path()))
                .is_empty()
        );
        assert_eq!(
            unread(&gradual),
            [(cloud.clone(), true), (local.clone(), false)]
        );
        assert!(watch.take().is_empty());

        let time = Duration::from_mins(1);
        assert_eq!(
            gradual.round(Limit::Local(time), || {
                assert_eq!(
                    open(&cloud).err().unwrap().kind(),
                    io::ErrorKind::WouldBlock
                );
                digests(dir.path())
            }),
            [sha1(2)]
        );
        assert_eq!(unread(&gradual), [(cloud.clone(), true)]);
        assert_eq!(watch.take(), [local]);

        assert_eq!(
            gradual.round(Limit::All(time), || digests(dir.path())),
            [sha1(2), sha1(1)]
        );
        assert!(gradual.is_complete());
        assert_eq!(gradual.files_read(), 2);
        assert_eq!(watch.take(), [cloud.as_path()]);

        // Known now, so a launch finds it and only then downloads it.
        assert_eq!(digests(dir.path()), [sha1(2), sha1(1)]);
        assert!(watch.take().is_empty());
    }

    #[test]
    fn rounds_without_time_still_end() {
        let dir = tempfile::tempdir().unwrap();
        for byte in 1..4 {
            // Written just now, so only the rounds themselves remember them.
            fs::write(dir.path().join(format!("{byte}.bin")), [byte; 64]).unwrap();
        }
        let mut gradual = Gradual::default();
        let watch = Watch::new(dir.path());
        for count in 1..4 {
            assert!(!gradual.is_complete() || count == 1);
            let found = gradual.round(Limit::Local(Duration::ZERO), || digests(dir.path()));
            assert_eq!(found.len(), count);
        }
        assert!(gradual.is_complete());
        assert_eq!(watch.take().len(), 3);
    }

    #[test]
    fn work_that_has_enough_leaves_the_cloud_alone() {
        identity::replace_cloud_test(in_cloud);
        let dir = tempfile::tempdir().unwrap();
        let (cloud, local) = (dir.path().join("a.cloud"), dir.path().join("b.bin"));
        fs::write(&cloud, [1; 64]).unwrap();
        fs::write(&local, [2; 64]).unwrap();
        let watch = Watch::new(dir.path());
        let has = |byte| {
            identity::local_first(|| digests(dir.path()), |found| found.contains(&sha1(byte)))
        };
        assert_eq!(has(2), [sha1(2)]);
        assert_eq!(watch.take(), [local]);
        assert_eq!(has(1), [sha1(2), sha1(1)]);
        assert!(watch.take().contains(&cloud));
    }

    #[test]
    fn a_copy_on_this_disk_comes_before_a_known_cloud_file() {
        identity::replace_cloud_test(in_cloud);
        let dir = tempfile::tempdir().unwrap();
        let (cloud, set) = (dir.path().join("a.cloud"), dir.path().join("set.zip"));
        fs::write(&cloud, [1; 64]).unwrap();
        archive(&set, &[("x.bin", &[1; 64])]);
        age(&cloud, 5);
        age(&set, 5);
        let paths = || {
            scan(dir.path(), |len| len == 64, |_| Some(()))
                .into_iter()
                .map(|((), path)| path)
                .collect::<Vec<_>>()
        };
        for _ in 0..2 {
            assert_eq!(paths(), [set.join("x.bin"), cloud.clone()]);
        }
    }

    #[test]
    fn a_known_member_that_left_its_archive_is_looked_for_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let set = dir.path().join("set.zip");
        archive(&set, &[("x.bin", &[1; 64])]);
        age(&set, 5);
        assert_eq!(digests(dir.path()), [sha1(1)]);
        replace(&set, || archive(&set, &[("y.bin", &[1; 64])]));

        let launch = || {
            let wanted = |image: &Image<'_>| (image.identity.sha1 == sha1(1)).then_some(());
            let found = scan(dir.path(), |len| len == 64, wanted);
            let path = found.into_iter().next().ok_or_else(missing_member)?.1;
            read(&path, 64).map(|_| path)
        };
        assert_eq!(identity::second_look(launch).unwrap(), set.join("y.bin"));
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
