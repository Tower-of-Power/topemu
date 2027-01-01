// SPDX-License-Identifier: MPL-2.0
//! What is known of a firmware file without reading it again.
//!
//! A BIOS folder can be in a folder that a cloud service synchronises. Its
//! files are then large to fetch and some are not on the disk at all. This
//! module keeps the digests of each file it has read, so that a file is read
//! once and not at every start, and lets a caller read a folder in steps.
//!
//! # Contract
//!
//! 1. A digest is kept with the path, the size and the modification time of
//!    its file. It counts only while all three are the same.
//! 2. A kept digest says where an image is. It never stands for bytes that a
//!    machine loads: whoever loads an image reads it and verifies it.
//! 3. A file changed less than [`SETTLED`] ago can change again with the same
//!    time, so its digests are not kept.
//! 4. The store is in memory. A host that wants it on disk saves [`export`]
//!    and names the file to [`restore_from`]. A damaged or older file is
//!    ignored.
//! 5. A cloud-only file ([`is_cloud_only`]) is recognised from its metadata.
//!    Reading it makes the system download it.
//! 6. [`Gradual`] limits what its work may read on the current thread. What
//!    was not read is listed, and the work runs again later.
//! 7. [`observed`] tells a host what its thread waits for.
//! 8. Other content can come with the same size and time: a tool that extracts
//!    files can give all of them one fixed date. So kept digests are never the
//!    reason for a missing image. [`local_first`] forgets those of the local
//!    files it relied on and looks once more before it gives up, and
//!    [`forget`] serves a player who asks for a new check.
//! 9. Content that is read whole and does not match its kept digests makes
//!    them forgotten. [`second_look`] then repeats work that failed.

use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, Metadata},
    io, mem,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_activity::{Step, small_step};

/// The age from which a modification time identifies a file's content. File
/// systems of memory cards count in steps of two seconds.
pub const SETTLED: Duration = Duration::from_secs(3);

/// Time enough for any local file.
const NO_HURRY: Duration = Duration::from_hours(24);

/// The format of [`export`]. Another number is an unknown file.
const FORMAT: u32 = 1;

/// The size and the digests of one image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub size: u64,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

impl Identity {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            size: bytes.len() as u64,
            sha1: Sha1::digest(bytes).into(),
            sha256: Sha256::digest(bytes).into(),
        }
    }

    /// The SHA-1 in lower-case hexadecimal, as the catalogues write it.
    #[must_use]
    pub fn sha1_hex(&self) -> String {
        hex(&self.sha1)
    }

    /// The SHA-256 in lower-case hexadecimal.
    #[must_use]
    pub fn sha256_hex(&self) -> String {
        hex(&self.sha256)
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut bytes = [0; N];
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(bytes)
}

/// What the metadata of a file says about its content.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Stamp {
    len: u64,
    /// Nanoseconds from the Unix epoch. `None` identifies nothing.
    modified: Option<i64>,
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        let nanoseconds = |time: SystemTime| match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_nanos()).ok(),
            Err(before) => i64::try_from(before.duration().as_nanos())
                .ok()
                .map(|nanoseconds| -nanoseconds),
        };
        Self {
            len: meta.len(),
            modified: meta.modified().ok().and_then(nanoseconds),
        }
    }

    fn is_settled(self, now: SystemTime) -> bool {
        let Ok(now) = now.duration_since(UNIX_EPOCH) else {
            return false;
        };
        self.modified.is_some_and(|modified| {
            (now.as_nanos().cast_signed() - i128::from(modified)).unsigned_abs()
                >= SETTLED.as_nanos()
        })
    }
}

/// A file of a folder, as its metadata describes it.
#[derive(Clone, Debug)]
pub(super) struct Source {
    pub path: PathBuf,
    pub len: u64,
    pub stamp: Stamp,
    pub cloud: bool,
}

impl Source {
    pub fn new(path: PathBuf, meta: &Metadata) -> Self {
        Self {
            len: meta.len(),
            stamp: Stamp::of(meta),
            cloud: is_cloud_only(&path, meta),
            path,
        }
    }

    /// Whether the file is still the one this describes.
    pub fn is_unchanged(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|meta| Stamp::of(&meta) == self.stamp)
    }
}

type CloudTest = fn(&Path, &Metadata) -> bool;

static CLOUD_TEST: RwLock<CloudTest> = RwLock::new(system_cloud_test);

/// Whether the content of a file is only in the cloud, so that reading it
/// downloads it. Nothing is opened to answer.
#[must_use]
pub fn is_cloud_only(path: &Path, meta: &Metadata) -> bool {
    let test = *CLOUD_TEST.read().unwrap_or_else(PoisonError::into_inner);
    test(path, meta)
}

/// Replace the test behind [`is_cloud_only`] for the whole process, so that a
/// test needs no cloud service. Tests share it: decide by the path.
#[doc(hidden)]
pub fn replace_cloud_test(test: CloudTest) {
    *CLOUD_TEST.write().unwrap_or_else(PoisonError::into_inner) = test;
}

#[cfg(target_os = "macos")]
fn system_cloud_test(_: &Path, meta: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    /// `<sys/stat.h>`: the file has no content on this disk.
    const SF_DATALESS: u32 = 0x4000_0000;
    meta.st_flags() & SF_DATALESS != 0
}

#[cfg(windows)]
fn system_cloud_test(_: &Path, meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    meta.file_attributes() & (FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system_cloud_test(_: &Path, _: &Metadata) -> bool {
    false
}

/// One image that was read.
#[derive(Clone, Debug)]
struct Known {
    /// Of the file, or of the archive that holds the member.
    stamp: Stamp,
    /// `None` is an archive member that cannot be decoded.
    identity: Option<Identity>,
    /// What scanners derived from the bytes, each under its own key.
    facts: BTreeMap<String, String>,
    used: bool,
}

/// The directory of an archive: the names and sizes of its usable members.
#[derive(Clone, Debug)]
struct Listing {
    stamp: Stamp,
    members: Vec<(String, u64)>,
    used: bool,
}

#[derive(Debug, Default)]
struct Store {
    images: HashMap<PathBuf, Known>,
    archives: HashMap<PathBuf, Listing>,
    changed: bool,
    /// What an earlier process saved, until it is first needed.
    saved: Vec<PathBuf>,
}

#[derive(Deserialize, Serialize)]
struct Saved {
    format: u32,
    images: Vec<SavedImage>,
    archives: Vec<SavedArchive>,
}

#[derive(Deserialize, Serialize)]
struct SavedImage {
    path: String,
    len: u64,
    modified: i64,
    size: u64,
    /// Both empty for a member that cannot be decoded.
    sha1: String,
    sha256: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    facts: BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize)]
struct SavedArchive {
    path: String,
    len: u64,
    modified: i64,
    members: Vec<(String, u64)>,
}

impl Store {
    fn image(&mut self, path: &Path, stamp: Stamp) -> Option<&mut Known> {
        let known = self.images.get_mut(path)?;
        known.used = true;
        (known.stamp == stamp).then_some(known)
    }

    fn archive(&mut self, path: &Path, stamp: Stamp) -> Option<&Listing> {
        let listing = self.archives.get_mut(path)?;
        listing.used = true;
        (listing.stamp == stamp).then_some(listing)
    }

    /// Entries that were not read in this process only. They never replace
    /// one that was. Returns whether the file is usable.
    fn restore(&mut self, saved: &[u8]) -> bool {
        let Ok(saved) = serde_json::from_slice::<Saved>(saved) else {
            return false;
        };
        if saved.format != FORMAT {
            return false;
        }
        for image in saved.images {
            let identity = match (image.sha1.as_str(), image.sha256.as_str()) {
                ("", "") => None,
                (sha1, sha256) => {
                    let (Some(sha1), Some(sha256)) = (unhex(sha1), unhex(sha256)) else {
                        continue;
                    };
                    Some(Identity {
                        size: image.size,
                        sha1,
                        sha256,
                    })
                }
            };
            self.images
                .entry(PathBuf::from(image.path))
                .or_insert(Known {
                    stamp: Stamp {
                        len: image.len,
                        modified: Some(image.modified),
                    },
                    identity,
                    facts: image.facts,
                    used: false,
                });
        }
        for archive in saved.archives {
            self.archives
                .entry(PathBuf::from(archive.path))
                .or_insert(Listing {
                    stamp: Stamp {
                        len: archive.len,
                        modified: Some(archive.modified),
                    },
                    members: archive.members,
                    used: false,
                });
        }
        true
    }

    /// The file to save, in path order, if something changed since the last
    /// one. A path that is not text stays in memory.
    fn export(&mut self) -> Option<Vec<u8>> {
        if !mem::take(&mut self.changed) {
            return None;
        }
        let mut images: Vec<_> = self
            .images
            .iter()
            .filter_map(|(path, known)| {
                let digests = known.identity.as_ref();
                Some(SavedImage {
                    path: path.to_str()?.to_owned(),
                    len: known.stamp.len,
                    modified: known.stamp.modified?,
                    size: digests.map_or(0, |identity| identity.size),
                    sha1: digests.map_or_else(String::new, Identity::sha1_hex),
                    sha256: digests.map_or_else(String::new, Identity::sha256_hex),
                    facts: known.facts.clone(),
                })
            })
            .collect();
        images.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let mut archives: Vec<_> = self
            .archives
            .iter()
            .filter_map(|(path, listing)| {
                Some(SavedArchive {
                    path: path.to_str()?.to_owned(),
                    len: listing.stamp.len,
                    modified: listing.stamp.modified?,
                    members: listing.members.clone(),
                })
            })
            .collect();
        archives.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        serde_json::to_vec(&Saved {
            format: FORMAT,
            images,
            archives,
        })
        .ok()
    }

    fn forget_unused(&mut self, folder: &Path) {
        let count = self.images.len() + self.archives.len();
        self.images
            .retain(|path, known| known.used || !path.starts_with(folder));
        self.archives
            .retain(|path, listing| listing.used || !path.starts_with(folder));
        self.changed |= count != self.images.len() + self.archives.len();
    }

    /// Drop what is known of a file, of the members of an archive or of the
    /// files below a folder. The path of a member also drops the directory of
    /// its archive.
    fn forget(&mut self, path: &Path) {
        let count = self.images.len() + self.archives.len();
        self.images.retain(|image, _| !image.starts_with(path));
        self.archives
            .retain(|archive, _| !archive.starts_with(path) && !path.starts_with(archive));
        self.changed |= count != self.images.len() + self.archives.len();
    }
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(Mutex::default);

fn store() -> MutexGuard<'static, Store> {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    for file in mem::take(&mut store.saved) {
        if let Ok(saved) = fs::read(file) {
            store.restore(&saved);
        }
    }
    store
}

/// Use what an earlier process saved in `file`. It is read when an identity
/// is first asked for. A damaged file, or one of another format, adds nothing.
pub fn restore_from(file: PathBuf) {
    STORE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .saved
        .push(file);
}

/// The content of the file to save, or `None` when nothing is new since the
/// last call.
#[must_use]
pub fn export() -> Option<Vec<u8>> {
    store().export()
}

/// Drop what is known of files below `folder` that nobody asked for in this
/// process. Call it after a complete scan: those files are gone.
pub fn forget_unused(folder: &Path) {
    store().forget_unused(folder);
}

/// Drop what is known of a file, of an archive or of every file below a
/// folder, so that the next search reads them again.
pub fn forget(path: &Path) {
    store().forget(path);
}

thread_local! {
    static SCOPE: RefCell<Option<Scope>> = const { RefCell::new(None) };
    /// How many files this thread found replaced: see [`replaced`].
    static REPLACED: Cell<u64> = const { Cell::new(0) };
}

/// What the work of [`Gradual::round`] may read.
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    /// Only what is known already.
    Known,
    /// Files on this disk, until the time is over.
    Local(Duration),
    /// Every file, until the time is over.
    All(Duration),
}

#[derive(Debug, Default)]
struct Scope {
    cloud: bool,
    /// An image whose identity is known may be read, wherever it is.
    loads: bool,
    /// `None` reads nothing.
    until: Option<Instant>,
    /// A file was read in this round.
    started: bool,
    done: HashSet<PathBuf>,
    failed: HashSet<PathBuf>,
    deferred: BTreeMap<PathBuf, bool>,
    /// The local files of which this round used kept digests.
    trusted: HashSet<PathBuf>,
    /// What [`SETTLED`] keeps out of the store.
    fresh: Store,
    /// The files of each folder in this round.
    folders: HashMap<PathBuf, Vec<Source>>,
}

impl Scope {
    fn start(&mut self, limit: Limit) {
        let (cloud, time) = match limit {
            Limit::Known => (false, None),
            Limit::Local(time) => (false, Some(time)),
            Limit::All(time) => (true, Some(time)),
        };
        self.cloud = cloud;
        self.until = time.map(|time| Instant::now() + time);
        self.started = false;
        self.deferred.clear();
        self.trusted.clear();
        self.folders.clear();
    }

    fn may_read(&mut self, path: &Path, cloud: bool) -> bool {
        if self.failed.contains(path) {
            return false;
        }
        // Each file waits for its first read only, so the rounds end.
        if self.done.contains(path) {
            return true;
        }
        // One file in each round, however short the time is.
        let in_time = self
            .until
            .is_some_and(|until| !self.started || Instant::now() < until);
        if in_time && (self.cloud || !cloud) {
            self.started = true;
            self.done.insert(path.to_owned());
            true
        } else {
            self.deferred.insert(path.to_owned(), cloud);
            false
        }
    }
}

/// Work that reads a BIOS folder in steps, such as a page that fills in.
///
/// Each round runs the same work again. It reads what its [`Limit`] allows,
/// and takes the files it may not read for absent. The work is complete when
/// [`Self::is_complete`] says so after a round.
#[derive(Debug, Default)]
pub struct Gradual {
    scope: Scope,
}

impl Gradual {
    /// Run `work` on this thread within `limit`.
    pub fn round<T>(&mut self, limit: Limit, work: impl FnOnce() -> T) -> T {
        struct Restore<'a> {
            own: &'a mut Scope,
            outer: Option<Scope>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                if let Some(own) = SCOPE.replace(self.outer.take()) {
                    *self.own = own;
                }
            }
        }
        let mut scope = mem::take(&mut self.scope);
        scope.start(limit);
        let _restore = Restore {
            outer: SCOPE.replace(Some(scope)),
            own: &mut self.scope,
        };
        work()
    }

    /// Whether the last round found everything it asked for.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.scope.deferred.is_empty()
    }

    /// The files that the last round did not read, and whether each is only
    /// in the cloud. A file stands for all the members of an archive.
    pub fn unread(&self) -> impl Iterator<Item = (&Path, bool)> {
        self.scope
            .deferred
            .iter()
            .map(|(path, cloud)| (path.as_path(), *cloud))
    }

    /// The files read so far.
    #[must_use]
    pub fn files_read(&self) -> usize {
        self.scope.done.len()
    }
}

/// Run work that reads firmware from the files of this disk, and from
/// cloud-only files only when that is not enough.
///
/// `work` runs again when `is_enough` refuses its result: first without the
/// kept digests of the local files it used, which can be those of an older
/// content, then with the cloud-only files that were left out. A cloud-only
/// file whose digests are known is never left out: the work finds it, and
/// reading it downloads it.
///
/// Inside a [`Gradual::round`] the limit of the round counts, and `work` runs
/// once.
pub fn local_first<T>(mut work: impl FnMut() -> T, is_enough: impl Fn(&T) -> bool) -> T {
    if scope(|_| ()).is_some() {
        return work();
    }
    let mut gradual = Gradual::default();
    gradual.scope.loads = true;
    let mut found = gradual.round(Limit::Local(NO_HURRY), &mut work);
    if is_enough(&found) {
        return found;
    }
    let trusted = mem::take(&mut gradual.scope.trusted);
    if !trusted.is_empty() {
        for file in &trusted {
            forget(file);
        }
        found = gradual.round(Limit::Local(NO_HURRY), &mut work);
        if is_enough(&found) {
            return found;
        }
    }
    if gradual.is_complete() { found } else { work() }
}

/// Run `work`, and once more if it failed after it read a file whose content
/// was not the one its kept digests promised. They are forgotten by then, so
/// the second run finds the image where it is now.
///
/// # Errors
/// Those of the last run.
pub fn second_look<T, E>(work: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    second_look_if(work, Result::is_err)
}

/// [`second_look`] for work that says in another way that it failed.
pub fn second_look_if<T>(mut work: impl FnMut() -> T, failed: impl Fn(&T) -> bool) -> T {
    let before = REPLACED.get();
    let first = work();
    if failed(&first) && REPLACED.get() != before {
        work()
    } else {
        first
    }
}

/// Note that the kept digests of `file` are not those of its content.
pub(super) fn replaced(file: &Path) {
    forget(file);
    REPLACED.set(REPLACED.get() + 1);
}

/// Note that kept digests stand for the content of `source` in this round. A
/// file that the round itself has read needs no second look.
pub(super) fn trust(source: &Source) {
    if scope(|scope| !scope.done.contains(&source.path)) == Some(true) {
        trust_in_part(source);
    }
}

/// [`trust`] for an archive of which this round read other members.
pub(super) fn trust_in_part(source: &Source) {
    if !source.cloud {
        scope(|scope| scope.trusted.insert(source.path.clone()));
    }
}

fn scope<T>(work: impl FnOnce(&mut Scope) -> T) -> Option<T> {
    SCOPE.with_borrow_mut(|scope| scope.as_mut().map(work))
}

/// Ask before the content of `path` is read for its identity.
pub(super) fn may_read(path: &Path, cloud: bool) -> bool {
    scope(|scope| scope.may_read(path, cloud)).unwrap_or(true)
}

/// Whether a launch may read the image at `path` although its file is only in
/// the cloud: it is the one the launch looks for.
pub(super) fn may_load(path: &Path, stamp: Stamp) -> bool {
    scope(|scope| scope.loads).unwrap_or(true) && known(path, stamp).flatten().is_some()
}

/// Report a file that could not be read, so that later rounds skip it.
pub(super) fn cannot_read(path: &Path) {
    scope(|scope| scope.failed.insert(path.to_owned()));
}

/// The listing of `folder` from earlier in this round.
pub(super) fn listed(folder: &Path) -> Option<Vec<Source>> {
    scope(|scope| scope.folders.get(folder).cloned()).flatten()
}

pub(super) fn keep_listed(folder: &Path, files: &[Source]) {
    scope(|scope| scope.folders.insert(folder.to_owned(), files.to_vec()));
}

/// The identity of an image that was read before. The inner `None` is an
/// archive member that cannot be decoded.
#[allow(clippy::option_option)] // Unknown, or known to be unusable.
pub(super) fn known(path: &Path, stamp: Stamp) -> Option<Option<Identity>> {
    let find = |store: &mut Store| store.image(path, stamp).map(|known| known.identity);
    find(&mut store()).or_else(|| scope(|scope| find(&mut scope.fresh)).flatten())
}

pub(super) fn learn(path: &Path, stamp: Stamp, identity: Option<Identity>) {
    let known = Known {
        stamp,
        identity,
        facts: BTreeMap::new(),
        used: true,
    };
    if stamp.is_settled(SystemTime::now()) {
        let mut store = store();
        store.changed = true;
        store.images.insert(path.to_owned(), known);
    } else {
        scope(|scope| scope.fresh.images.insert(path.to_owned(), known));
    }
}

pub(super) fn fact(path: &Path, stamp: Stamp, key: &str) -> Option<String> {
    let find = |store: &mut Store| store.image(path, stamp)?.facts.get(key).cloned();
    find(&mut store()).or_else(|| scope(|scope| find(&mut scope.fresh)).flatten())
}

pub(super) fn learn_fact(path: &Path, stamp: Stamp, key: &str, value: &str) {
    let add = |store: &mut Store| {
        if let Some(known) = store.image(path, stamp) {
            known.facts.insert(key.to_owned(), value.to_owned());
            store.changed = true;
        }
    };
    add(&mut store());
    scope(|scope| add(&mut scope.fresh));
}

pub(super) fn members(path: &Path, stamp: Stamp) -> Option<Vec<(String, u64)>> {
    let find = |store: &mut Store| {
        store
            .archive(path, stamp)
            .map(|listing| listing.members.clone())
    };
    find(&mut store()).or_else(|| scope(|scope| find(&mut scope.fresh)).flatten())
}

pub(super) fn learn_members(path: &Path, stamp: Stamp, members: Vec<(String, u64)>) {
    let listing = Listing {
        stamp,
        members,
        used: true,
    };
    if stamp.is_settled(SystemTime::now()) {
        let mut store = store();
        store.changed = true;
        store.archives.insert(path.to_owned(), listing);
    } else {
        scope(|scope| scope.fresh.archives.insert(path.to_owned(), listing));
    }
}

/// Why a file was left for a later round.
pub(super) fn not_read_yet(cloud: bool) -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        if cloud {
            "The file is only in the cloud."
        } else {
            "The file was not checked yet."
        },
    )
}

static WATCHES: Mutex<Vec<(PathBuf, Vec<PathBuf>)>> = Mutex::new(Vec::new());

fn watches() -> MutexGuard<'static, Vec<(PathBuf, Vec<PathBuf>)>> {
    WATCHES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The firmware files below one folder that any thread opens, for tests of
/// what a start reads.
#[doc(hidden)]
#[derive(Debug)]
pub struct Watch(PathBuf);

impl Watch {
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        watches().push((folder.to_owned(), Vec::new()));
        Self(folder.to_owned())
    }

    /// The files opened since the last call, in order.
    #[must_use]
    pub fn take(&self) -> Vec<PathBuf> {
        watches()
            .iter_mut()
            .find(|(folder, _)| *folder == self.0)
            .map(|(_, opened)| mem::take(opened))
            .unwrap_or_default()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        watches().retain(|(folder, _)| *folder != self.0);
    }
}

/// What a thread does with firmware files.
#[derive(Clone, Copy, Debug)]
pub enum Activity<'a> {
    /// Look in a folder for an image.
    Search(&'a Path),
    /// Read a file. One that is only in the cloud is downloaded first.
    Read { file: &'a Path, cloud: bool },
}

/// Kept until the activity ends.
pub type Guard = Option<Box<dyn Any>>;

type Observer = Rc<dyn Fn(Activity<'_>) -> Guard>;

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// Run `work` and call `observer` at the start of each [`Activity`] of this
/// thread. What it returns is dropped at the end of the activity.
pub fn observed<T>(
    observer: impl Fn(Activity<'_>) -> Guard + 'static,
    work: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Observer>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.set(self.0.take());
        }
    }
    let _restore = Restore(OBSERVER.replace(Some(Rc::new(observer))));
    work()
}

pub(super) fn begin(activity: Activity<'_>) -> Guard {
    let observer = OBSERVER.with_borrow(Clone::clone)?;
    observer(activity)
}

/// A firmware file that is being read.
pub(super) struct Opening {
    _activity: Guard,
    _step: Step,
}

/// Every open of a firmware file passes here. Keep the answer while it is read.
pub(super) fn opening(file: &Path, cloud: bool) -> Opening {
    for (folder, opened) in watches().iter_mut() {
        if file.starts_with(folder) {
            opened.push(file.to_owned());
        }
    }
    let place = if cloud { " from the cloud" } else { "" };
    Opening {
        _activity: begin(Activity::Read { file, cloud }),
        _step: small_step!(Firmware, "Read {}{place}", file.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(modified: i64) -> Stamp {
        Stamp {
            len: 4,
            modified: Some(modified),
        }
    }

    fn store_with(path: &str, modified: i64) -> Store {
        let mut store = Store::default();
        store.images.insert(
            path.into(),
            Known {
                stamp: stamp(modified),
                identity: Some(Identity::of(b"test")),
                facts: BTreeMap::from([("kind".into(), "a".into())]),
                used: true,
            },
        );
        store.archives.insert(
            "/bios/set.zip".into(),
            Listing {
                stamp: stamp(modified),
                members: vec![("a.bin".into(), 4)],
                used: true,
            },
        );
        store.changed = true;
        store
    }

    #[test]
    fn a_saved_store_comes_back_and_counts_only_for_the_same_stamp() {
        let saved = store_with("/bios/a.bin", 7).export().unwrap();
        let mut store = Store::default();
        assert!(store.restore(&saved));
        let path = Path::new("/bios/a.bin");
        let known = store.image(path, stamp(7)).unwrap();
        assert_eq!(known.identity, Some(Identity::of(b"test")));
        assert_eq!(known.facts["kind"], "a");
        assert!(store.image(path, stamp(8)).is_none());
        assert!(store.image(path, Stamp { len: 5, ..stamp(7) }).is_none());
        assert_eq!(
            store
                .archive(Path::new("/bios/set.zip"), stamp(7))
                .unwrap()
                .members,
            [("a.bin".to_owned(), 4)]
        );
        // Nothing is new, so nothing is written.
        assert_eq!(store.export(), None);
    }

    #[test]
    fn a_damaged_or_older_file_is_ignored() {
        let saved = store_with("/bios/a.bin", 7).export().unwrap();
        let text = String::from_utf8(saved).unwrap();
        for damaged in [
            String::new(),
            "{}".into(),
            text[..text.len() / 2].into(),
            text.replace("\"format\":1", "\"format\":0"),
        ] {
            let mut store = Store::default();
            assert!(!store.restore(damaged.as_bytes()), "{damaged}");
            assert!(store.images.is_empty() && store.archives.is_empty());
        }
        // A digest that is none is not one of zeros.
        let sha1 = Identity::of(b"test").sha1_hex();
        let mut store = Store::default();
        assert!(store.restore(text.replace(&sha1, "xyz").as_bytes()));
        assert!(store.images.is_empty());
    }

    #[test]
    fn a_file_named_to_restore_from_is_used_and_a_damaged_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("a.bin");
        let saved = store_with(image.to_str().unwrap(), 7).export().unwrap();
        let (good, damaged) = (dir.path().join("good"), dir.path().join("damaged"));
        fs::write(&damaged, &saved[..saved.len() / 2]).unwrap();
        fs::write(&good, saved).unwrap();
        restore_from(damaged);
        assert!(store().image(&image, stamp(7)).is_none());
        restore_from(dir.path().join("missing"));
        restore_from(good);
        assert!(store().image(&image, stamp(7)).is_some());
    }

    #[test]
    fn what_was_read_now_wins_over_the_saved_file() {
        let saved = store_with("/bios/a.bin", 7).export().unwrap();
        let mut store = store_with("/bios/a.bin", 9);
        assert!(store.restore(&saved));
        assert!(store.image(Path::new("/bios/a.bin"), stamp(9)).is_some());
    }

    #[test]
    fn files_that_are_gone_are_dropped_from_their_folder_only() {
        let saved = store_with("/bios/a.bin", 7).export().unwrap();
        let other = store_with("/other/b.bin", 7).export().unwrap();
        let mut store = Store::default();
        assert!(store.restore(&saved) && store.restore(&other));
        store.image(Path::new("/bios/set.zip"), stamp(7));
        store.archive(Path::new("/bios/set.zip"), stamp(7));
        store.forget_unused(Path::new("/bios"));
        assert!(store.changed);
        assert!(!store.images.contains_key(Path::new("/bios/a.bin")));
        assert!(store.images.contains_key(Path::new("/other/b.bin")));
        assert!(store.archives.contains_key(Path::new("/bios/set.zip")));
    }

    #[test]
    fn a_folder_a_file_and_a_member_can_be_forgotten() {
        let saved = store_with("/bios/a.bin", 7).export().unwrap();
        let other = store_with("/bios/set.zip/a.bin", 7).export().unwrap();
        let after = |path: &str| {
            let mut store = Store::default();
            assert!(store.restore(&saved) && store.restore(&other));
            store.forget(Path::new(path));
            (store.images.len(), store.archives.len(), store.changed)
        };
        assert_eq!(after("/other"), (2, 1, false));
        assert_eq!(after("/bios"), (0, 0, true));
        assert_eq!(after("/bios/a.bin"), (1, 1, true));
        assert_eq!(after("/bios/set.zip"), (1, 0, true));
        assert_eq!(after("/bios/set.zip/a.bin"), (1, 0, true));
    }

    #[test]
    fn only_a_replaced_file_gives_failed_work_a_second_look() {
        let count = Cell::new(0);
        let run = |replaces: bool, succeeds_at: u32| {
            count.set(0);
            second_look(|| {
                count.set(count.get() + 1);
                if replaces {
                    replaced(Path::new("/nowhere/a.bin"));
                }
                (count.get() >= succeeds_at).then_some(()).ok_or(())
            })
        };
        assert!(run(false, 2).is_err());
        assert_eq!(count.get(), 1);
        assert!(run(true, 1).is_ok());
        assert_eq!(count.get(), 1);
        assert!(run(true, 2).is_ok());
        assert_eq!(count.get(), 2);
        assert!(run(true, 9).is_err());
        assert_eq!(count.get(), 2);
    }

    #[test]
    fn a_time_near_now_identifies_nothing() {
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let at = |seconds: i64| Stamp {
            len: 1,
            modified: Some(seconds * 1_000_000_000),
        };
        assert!(at(997).is_settled(now) && at(1003).is_settled(now) && at(-5).is_settled(now));
        assert!(!at(998).is_settled(now) && !at(1002).is_settled(now));
        let unknown = Stamp {
            len: 1,
            modified: None,
        };
        assert!(!unknown.is_settled(now));
    }
}
