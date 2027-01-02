// SPDX-License-Identifier: MPL-2.0
//! The files of a session's declared save media (ADR-0070 §2.7 and §2.10).
//!
//! A start opens a [`SaveStore`], attaches each medium it has, and hands the
//! bytes to the machine. The driver then takes the store from the session and
//! moves writes from the session's [`SaveSet`] to one thread that does them.
//!
//! # Rules
//!
//! 1. A medium is locked from [`SaveStore::attach`] until the session ends. If
//!    another process or another machine has it, the medium starts detached with
//!    the bytes of the file. Without locks in the file system, rule 2 remains.
//! 2. Before a write, the file must hold what this session read or wrote last.
//!    If it does not, it stays as it is and the medium detaches.
//! 3. The first write over an existing file, and every one that the player asked
//!    for (*Keep these saves*), puts a copy into `backups` first. If that fails,
//!    the file is not written.
//! 4. The memory is written before its clock part. If the second write fails,
//!    both are tried again.
//! 5. Lock files stay. Removing one that another process has just opened would
//!    let two of them hold "the" lock.
//! 6. The times here are the host's and reach no machine.
//! 7. The file of a unit is opened when the unit goes in. After the unit has left
//!    and its last bytes are on the disk, the file is closed and unlocked, and
//!    another machine can have it. A unit that comes back before that has the
//!    bytes of this session, not those of the disk (ADR-0070 U10). A detached
//!    one stays open and locked, because the player can still keep its bytes.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest as _, Sha256};
use top_session::{
    WriteAck,
    save_set::{DetachReason, SaveKey, SaveSet, UnitTag, Waiting},
};

use crate::{
    Event, bram_backup,
    events::EventSender,
    io_worker::{at_path, atomic_replace, read_optional, sync_dir, worker_gone},
    save_names::SaveFiles,
    save_units::Unit,
    session::RuntimeSession,
};

/// A medium is written when it rested this long (ADR-0070 B2),
const REST: Duration = Duration::from_millis(500);
/// or this long after its first change.
const LATEST: Duration = Duration::from_secs(3);
/// The first pause after a failed write. It doubles up to a minute.
const RETRY: Duration = Duration::from_secs(1);

mod overlay;

pub(crate) use overlay::read_family_overlay;

type Digest = [u8; 32];

fn digest(bytes: &[u8]) -> Digest {
    Sha256::digest(bytes).into()
}

/// The length that a file of a memory must have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileSize {
    Exactly(u64),
    UpTo(u64),
}

/// What a start finds of one medium.
#[derive(Debug, Default)]
pub struct Attached {
    /// `None` if there is no file. The machine then gets the first image.
    pub memory: Option<Vec<u8>>,
    pub clock: Option<Vec<u8>>,
    /// Why the medium starts without a way to its file. The session passes it to
    /// [`SaveSet::detach`].
    pub detached: Option<DetachReason>,
}

/// One file, and what it should hold.
struct Kept {
    path: PathBuf,
    /// What this session read or wrote last. `None` for no file.
    base: Option<Digest>,
    /// Bytes of a write that failed. They may have reached the file before the
    /// failure.
    tried: Option<Digest>,
    /// The last contents that this session put into the backups.
    copied: Option<Digest>,
}

impl Kept {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            base: None,
            tried: None,
            copied: None,
        }
    }

    /// Reads the file, and whether it is what this session left there.
    fn look(&self) -> io::Result<(Option<Vec<u8>>, bool)> {
        let found = read_optional(&self.path).map_err(|error| at_path(&self.path, error))?;
        let now = found.as_deref().map(digest);
        let ours = now == self.base || now.is_some() && now == self.tried;
        Ok((found, ours))
    }

    /// Replaces the file, which now holds `found`.
    fn replace(
        &mut self,
        found: Option<Vec<u8>>,
        bytes: &[u8],
        keep: bool,
        replace: &mut Replace,
    ) -> io::Result<()> {
        let new = digest(bytes);
        let old = found.as_deref().map(digest);
        if old == Some(new) {
            // The write before may have failed after the rename.
            sync_dir(self.path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        } else {
            if let Some(found) = found
                && (keep || self.copied.is_none())
                && self.copied != old
            {
                bram_backup::copy(&self.path, &found)?;
                self.copied = old;
            }
            self.tried = Some(new);
            replace(&self.path, bytes)?;
        }
        self.base = Some(new);
        self.tried = None;
        Ok(())
    }
}

enum Lock {
    /// The file is locked while this is open.
    Held { _file: File },
    /// Another process or another machine has it.
    Taken,
    /// The file system has no locks, or the folder cannot be written.
    Unavailable,
}

/// `<file>.lock`.
fn lock_path(path: &Path) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(".lock");
    name.into()
}

fn lock(path: &Path) -> Lock {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path(path));
    let Ok(file) = file else {
        return Lock::Unavailable;
    };
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Lock::Held { _file: file },
        Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Lock::Taken
        }
        Err(_) => Lock::Unavailable,
    }
}

struct Medium {
    lock: Lock,
    overlay: Option<overlay::Overlay>,
    memory: Option<Kept>,
    clock: Option<Kept>,
}

impl Medium {
    fn new(dir: &Path, files: &SaveFiles) -> io::Result<Self> {
        let kept = |name: &Option<String>| name.as_ref().map(|name| Kept::new(dir.join(name)));
        let mut medium = Self {
            lock: Lock::Taken,
            overlay: None,
            memory: kept(&files.memory),
            clock: kept(&files.clock),
        };
        medium.lock = lock(medium.path().ok_or(io::ErrorKind::InvalidInput)?);
        Ok(medium)
    }

    /// Locks and reads the files.
    fn open(dir: &Path, files: &SaveFiles, size: FileSize) -> io::Result<(Self, Attached)> {
        let mut medium = Self::new(dir, files)?;
        let read = |kept: &mut Option<Kept>| {
            let Some(kept) = kept else {
                return Ok(None);
            };
            let found = read_optional(&kept.path).map_err(|error| at_path(&kept.path, error))?;
            kept.base = found.as_deref().map(digest);
            Ok::<_, io::Error>(found)
        };
        let memory = read(&mut medium.memory)?;
        let clock = read(&mut medium.clock)?;
        if let (Some(bytes), Some(kept)) = (&memory, &medium.memory) {
            let found = bytes.len() as u64;
            let (fits, wanted) = match size {
                FileSize::Exactly(size) => (found == size, format!("{size}")),
                FileSize::UpTo(most) => (found <= most, format!("at most {most}")),
            };
            if !fits {
                let error = io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("the save has {found} bytes and needs {wanted}"),
                );
                return Err(at_path(&kept.path, error));
            }
        }
        let detached = matches!(medium.lock, Lock::Taken).then_some(DetachReason::Locked);
        let found = Attached {
            memory,
            clock,
            detached,
        };
        Ok((medium, found))
    }

    /// The file that stands for the medium: its memory, or a clock without one.
    fn path(&self) -> Option<&Path> {
        let kept = self.memory.as_ref().or(self.clock.as_ref())?;
        Some(&kept.path)
    }

    fn write(&mut self, job: &Job, replace: &mut Replace) -> io::Result<Option<DetachReason>> {
        // The player may have closed the other session since.
        if matches!(self.lock, Lock::Taken)
            && let Some(path) = self.path()
        {
            self.lock = lock(path);
            if matches!(self.lock, Lock::Taken) {
                return Ok(Some(DetachReason::Locked));
            }
        }
        // Look at both files before either changes.
        let encoded = self
            .overlay
            .as_ref()
            .zip(job.memory.as_deref())
            .map(|(overlay, body)| overlay.encode(body))
            .transpose()?;
        let mut parts = Vec::with_capacity(2);
        for (kept, bytes) in [
            (
                &mut self.memory,
                encoded.as_deref().or(job.memory.as_deref()),
            ),
            (&mut self.clock, job.clock.as_deref()),
        ] {
            if let (Some(kept), Some(bytes)) = (kept, bytes) {
                let (found, ours) = kept.look()?;
                if !ours && !job.keep {
                    return Ok(Some(DetachReason::Replaced));
                }
                parts.push((kept, found, bytes));
            }
        }
        for (kept, found, bytes) in parts {
            kept.replace(found, bytes, job.keep, replace)
                .map_err(|error| at_path(&kept.path, error))?;
        }
        Ok(None)
    }
}

/// The folder of save files, for one start.
#[derive(Clone, Debug)]
pub struct SaveFolder {
    pub path: PathBuf,
    /// The player starts without a file that does not fit (ADR-0070 B4). It
    /// stays as it is, and its medium starts as new and detached.
    pub leave_unfit: bool,
}

impl From<PathBuf> for SaveFolder {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            leave_unfit: false,
        }
    }
}

/// The files of the media of one start. The driver takes it from the session
/// with `RuntimeSession::take_save_store`.
pub struct SaveStore {
    dir: PathBuf,
    leave_unfit: bool,
    media: BTreeMap<SaveKey, Medium>,
}

impl SaveStore {
    /// # Errors
    /// Reports a folder that cannot be made.
    pub fn open(folder: impl Into<SaveFolder>) -> io::Result<Self> {
        let SaveFolder {
            path: dir,
            leave_unfit,
        } = folder.into();
        fs::create_dir_all(&dir).map_err(|error| at_path(&dir, error))?;
        Ok(Self {
            dir,
            leave_unfit,
            media: BTreeMap::new(),
        })
    }

    /// Locks and reads the files of one medium.
    ///
    /// # Errors
    /// Names a file that cannot be read, a medium that is attached already, and
    /// one without a file. A file of another length is an `InvalidData` error,
    /// if the start does not leave it out ([`SaveFolder::leave_unfit`]).
    pub fn attach(
        &mut self,
        key: impl Into<SaveKey>,
        files: &SaveFiles,
        size: FileSize,
    ) -> io::Result<Attached> {
        let key = self.free(key.into())?;
        let (medium, found) = match Medium::open(&self.dir, files, size) {
            Err(error) if self.leave_unfit && error.kind() == io::ErrorKind::InvalidData => {
                let without = Attached {
                    detached: Some(DetachReason::Unfit),
                    ..Attached::default()
                };
                (Medium::new(&self.dir, files)?, without)
            }
            opened => opened?,
        };
        self.media.insert(key, medium);
        Ok(found)
    }

    fn free(&self, key: SaveKey) -> io::Result<SaveKey> {
        if self.media.contains_key(&key) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{key:?} is attached"),
            ));
        }
        Ok(key)
    }

    /// Starts the thread that writes. It wakes the calling one after each write.
    pub(crate) fn start(self) -> io::Result<SaveMedia> {
        self.start_with(Box::new(atomic_replace))
    }

    pub(crate) fn start_with(mut self, mut replace: Box<Replace>) -> io::Result<SaveMedia> {
        let clocks: BTreeSet<SaveKey> = self
            .media
            .iter()
            .filter(|(_, medium)| medium.clock.is_some())
            .map(|(&key, _)| key)
            .collect();
        let units = self
            .media
            .keys()
            .filter_map(|key| match key {
                SaveKey::Unit(unit) => Some(*unit),
                SaveKey::Place(_) => None,
            })
            .collect();
        let dir = self.dir.clone();
        let (orders, inbox) = mpsc::channel::<Order>();
        let (outbox, replies) = mpsc::channel();
        let core = thread::current();
        let join = thread::Builder::new()
            .name("top-save-media".into())
            .spawn(move || {
                for order in inbox {
                    let done = match order {
                        Order::Open(key, medium) => {
                            self.media.insert(key, *medium);
                            continue;
                        }
                        Order::Close(key) => {
                            // Unlocked before the answer, so that the caller
                            // can lock it again.
                            drop(self.media.remove(&key));
                            Done {
                                key,
                                write: None,
                                wrote_clock: false,
                                result: Ok(None),
                            }
                        }
                        Order::Write(job) => Done {
                            key: job.key,
                            write: job.write,
                            wrote_clock: job.clock.is_some(),
                            result: match self.media.get_mut(&job.key) {
                                Some(medium) => medium.write(&job, &mut *replace),
                                None => Err(io::Error::new(
                                    io::ErrorKind::NotFound,
                                    format!("{:?} has no file", job.key),
                                )),
                            },
                        },
                    };
                    if outbox.send(done).is_err() {
                        break;
                    }
                    core.unpark();
                }
            })?;
        Ok(SaveMedia {
            dir,
            orders,
            replies,
            join,
            clocks,
            units,
            ejected_clock_done: BTreeSet::new(),
            under_way: BTreeSet::new(),
            waits: BTreeMap::new(),
            failed: BTreeMap::new(),
        })
    }
}

type Replace = dyn FnMut(&Path, &[u8]) -> io::Result<()> + Send;

/// What the thread does, in this order.
enum Order {
    /// From now on the thread has this medium. There is no answer.
    Open(SaveKey, Box<Medium>),
    /// Let go of the medium and its lock.
    Close(SaveKey),
    Write(Job),
}

struct Job {
    key: SaveKey,
    /// Number of the write in the set. `None` for a clock part alone. If that
    /// fails, the next one is made anew, because the time has moved on.
    write: Option<u64>,
    memory: Option<Arc<[u8]>>,
    clock: Option<Vec<u8>>,
    keep: bool,
}

struct Done {
    key: SaveKey,
    write: Option<u64>,
    wrote_clock: bool,
    result: io::Result<Option<DetachReason>>,
}

struct Wait {
    revision: u64,
    first: Duration,
    last: Duration,
    /// A unit that left the machine is written at once (ADR-0070 B2).
    out: bool,
}

struct Failed {
    times: u64,
    retry_at: Duration,
}

/// Factory reset (ADR-0070 G5): the files of one medium go to the backups, and
/// the next start has its first image. No other medium changes. Returns whether
/// there was a file.
///
/// The machine that has the medium must be off: it would write the old contents
/// again.
///
/// # Errors
/// Reports a medium that a machine has, and a file that cannot be copied. That
/// file stays, and a second try finishes the work.
pub fn reset(dir: &Path, files: &SaveFiles) -> io::Result<bool> {
    let paths: Vec<PathBuf> = [&files.memory, &files.clock]
        .into_iter()
        .flatten()
        .map(|name| dir.join(name))
        .filter(|path| path.exists())
        .collect();
    // Without a file there is nothing to lock, and no lock file is made.
    if paths.is_empty() {
        return Ok(false);
    }
    let medium = Medium::new(dir, files)?;
    if matches!(medium.lock, Lock::Taken) {
        let error = io::Error::new(io::ErrorKind::ResourceBusy, "a running game has this save");
        return Err(at_path(&paths[0], error));
    }
    // Both copies first, so that a memory never stays behind without its clock.
    for path in &paths {
        fs::read(path)
            .and_then(|found| bram_backup::copy(path, &found))
            .map_err(|error| at_path(path, error))?;
    }
    for path in &paths {
        fs::remove_file(path).map_err(|error| at_path(path, error))?;
    }
    sync_dir(dir)?;
    Ok(true)
}

/// The file of a medium that no machine has, for a change by the player. It is
/// locked while this is there, so no machine takes it.
pub struct StoredMedium {
    medium: Medium,
    pub bytes: Vec<u8>,
}

impl StoredMedium {
    /// `None` for a medium without a file.
    ///
    /// # Errors
    /// `ResourceBusy` for a medium that a machine has, `InvalidData` for a file
    /// that does not have `size` bytes, and any that cannot be read.
    pub fn open(dir: &Path, files: &SaveFiles, size: u64) -> io::Result<Option<Self>> {
        let Some(path) = files.memory.as_ref().map(|name| dir.join(name)) else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        // Without a file there is nothing to lock, and no lock file is made.
        if !path.try_exists().map_err(|error| at_path(&path, error))? {
            return Ok(None);
        }
        let (medium, found) = Medium::open(dir, files, FileSize::Exactly(size))?;
        if matches!(medium.lock, Lock::Taken) {
            let error = io::Error::new(io::ErrorKind::ResourceBusy, "a running game has this save");
            return Err(at_path(&path, error));
        }
        Ok(found.memory.map(|bytes| Self { medium, bytes }))
    }

    /// Replaces the file with [`Self::bytes`]. A copy of the old one goes to the
    /// backups first.
    ///
    /// # Errors
    /// The file is as before: it cannot be copied or written, or another program
    /// has changed it.
    pub fn write(&mut self) -> io::Result<()> {
        let kept = self
            .medium
            .memory
            .as_mut()
            .ok_or(io::ErrorKind::Unsupported)?;
        let (found, ours) = kept.look()?;
        if !ours {
            let error = io::Error::other("another program changed this save");
            return Err(at_path(&kept.path, error));
        }
        kept.replace(found, &self.bytes, true, &mut atomic_replace)
            .map_err(|error| at_path(&kept.path, error))
    }
}

/// The driver's side of the writes: when each medium goes to the disk.
pub(crate) struct SaveMedia {
    dir: PathBuf,
    orders: Sender<Order>,
    replies: Receiver<Done>,
    join: thread::JoinHandle<()>,
    /// The media with a clock part in a file of its own.
    clocks: BTreeSet<SaveKey>,
    /// The units whose files are open.
    units: BTreeSet<UnitTag>,
    /// Ejected clocked units whose final post-eject clock write has succeeded
    /// (or had no clock to write) and are ready to forget and close.
    ejected_clock_done: BTreeSet<UnitTag>,
    /// Writes, and files that close.
    under_way: BTreeSet<SaveKey>,
    waits: BTreeMap<SaveKey, Wait>,
    failed: BTreeMap<SaveKey, Failed>,
}

impl SaveMedia {
    /// Takes the store of a session that has one.
    pub(crate) fn take(session: &mut dyn RuntimeSession) -> io::Result<Option<Self>> {
        session.take_save_store().map(SaveStore::start).transpose()
    }

    /// Writes what has rested or waited long enough.
    pub(crate) fn poll(
        &mut self,
        now: Duration,
        session: &mut dyn RuntimeSession,
        events: &EventSender,
    ) -> io::Result<()> {
        loop {
            match self.replies.try_recv() {
                Ok(done) => {
                    let result = self.finish(session, done, now);
                    report(result, events);
                }
                Err(TryRecvError::Empty) => break,
                Err(error) => return Err(worker_gone(error)),
            }
        }
        if let Some(set) = session.saves() {
            self.ejected_clock_done
                .retain(|&unit| set.socket_of(unit).is_none());
        }
        let waiting = waiting(session);
        self.waits
            .retain(|key, _| waiting.iter().any(|waiting| waiting.key == *key));
        for Waiting { key, revision, out } in waiting {
            let wait = self.waits.entry(key).or_insert(Wait {
                revision,
                first: now,
                last: now,
                out,
            });
            wait.out = out;
            if wait.revision != revision {
                wait.revision = revision;
                wait.last = now;
            }
            if self.due(key).is_some_and(|due| now >= due) {
                self.waits.remove(&key);
                self.offer(session, key)?;
            }
        }
        self.close_units(now, session)?;
        Ok(())
    }

    /// Closes the files of the units that are out and have nothing left to
    /// write, flushing a clocked unit's `.rtc` once before releasing its lock
    /// (ADR-0070 C4 and U10).
    fn close_units(&mut self, now: Duration, session: &mut dyn RuntimeSession) -> io::Result<()> {
        for unit in self.units.clone() {
            let key = SaveKey::Unit(unit);
            if self.under_way.contains(&key) {
                continue;
            }
            let Some(set) = session.saves() else {
                return Ok(());
            };
            if set.socket_of(unit).is_some()
                || set.detached(key).is_some()
                || set.pending_revision(key).is_some()
                || set.waiting().any(|waiting| waiting.key == key)
            {
                continue;
            }
            if self.clocks.contains(&key) && !self.ejected_clock_done.contains(&unit) {
                if self
                    .failed
                    .get(&key)
                    .is_some_and(|failed| now < failed.retry_at)
                {
                    continue;
                }
                if self.send_clock(session, key)? {
                    continue;
                }
                self.ejected_clock_done.insert(unit);
            }
            if session.saves().is_some_and(|set| set.forget(unit)) {
                session.save_unit_forgotten(unit);
                self.close_unit(unit)?;
            }
        }
        Ok(())
    }

    fn close_unit(&mut self, unit: UnitTag) -> io::Result<()> {
        let key = SaveKey::Unit(unit);
        self.units.remove(&unit);
        self.clocks.remove(&key);
        self.ejected_clock_done.remove(&unit);
        self.failed.remove(&key);
        self.orders.send(Order::Close(key)).map_err(worker_gone)?;
        self.under_way.insert(key);
        Ok(())
    }

    /// The bytes of a unit that is about to go in. This opens its file, unless
    /// the session still has the unit. The caller puts it in at once, or gives
    /// it back with [`Self::refused`].
    ///
    /// # Errors
    /// Names a file that cannot be read or has another length. Then nothing is
    /// open.
    pub(crate) fn open_unit(
        &mut self,
        unit: &Unit,
        now: Duration,
        session: &mut dyn RuntimeSession,
        events: &EventSender,
    ) -> io::Result<Attached> {
        let key = SaveKey::Unit(unit.tag);
        if let Some(image) = session.saves().and_then(|set| set.image(key)) {
            return Ok(Attached {
                memory: Some(image.to_vec()),
                ..Attached::default()
            });
        }
        // The lock of a file that is still closing would look like that of
        // another machine.
        while self.under_way.contains(&key) {
            let result = self.receive(session, now)?;
            report(result, events);
        }
        let (medium, found) = Medium::open(&self.dir, &unit.files, unit.size)?;
        let has_clock = medium.clock.is_some();
        self.orders
            .send(Order::Open(key, Box::new(medium)))
            .map_err(worker_gone)?;
        self.units.insert(unit.tag);
        if has_clock {
            self.clocks.insert(key);
        }
        self.ejected_clock_done.remove(&unit.tag);
        Ok(found)
    }

    /// Closes the file of a unit that the machine did not take.
    pub(crate) fn refused(
        &mut self,
        unit: UnitTag,
        session: &mut dyn RuntimeSession,
    ) -> io::Result<()> {
        let known = session
            .saves()
            .is_some_and(|set| set.image(SaveKey::Unit(unit)).is_some());
        if known || !self.units.contains(&unit) {
            return Ok(());
        }
        self.close_unit(unit)
    }

    fn due(&self, key: SaveKey) -> Option<Duration> {
        let wait = self.waits.get(&key)?;
        let rested = if wait.out {
            wait.first
        } else {
            (wait.last + REST).min(wait.first + LATEST)
        };
        let retry = self.failed.get(&key).map(|failed| failed.retry_at);
        Some(retry.map_or(rested, |retry| retry.max(rested)))
    }

    /// When to call [`Self::poll`] again if nothing else happens.
    pub(crate) fn deadline(&self) -> Option<Duration> {
        let waits = self.waits.keys().filter_map(|&key| self.due(key));
        let clock_retries = self
            .failed
            .iter()
            .filter(|(key, _)| !self.waits.contains_key(key) && self.clocks.contains(key))
            .map(|(_, failed)| failed.retry_at);
        waits.chain(clock_retries).min()
    }

    /// How often the worst medium failed in a row.
    pub(crate) fn failures(&self) -> u64 {
        let times = self.failed.values().map(|failed| failed.times);
        times.max().unwrap_or_default()
    }

    /// Waits for the writes under way, before the machine jumps to a state.
    pub(crate) fn settle(
        &mut self,
        now: Duration,
        session: &mut dyn RuntimeSession,
        events: &EventSender,
    ) {
        while !self.under_way.is_empty() {
            // A thread that is gone is reported by the next poll.
            if let Ok(result) = self.receive(session, now) {
                report(result, events);
            }
        }
    }

    /// Writes everything that waits, and every clock part, and waits for it.
    pub(crate) fn commit(
        &mut self,
        now: Duration,
        session: &mut dyn RuntimeSession,
    ) -> io::Result<()> {
        // A write that fails here is offered again below.
        while !self.under_way.is_empty() {
            let _ = self.receive(session, now)?;
        }
        self.waits.clear();
        let mut result = Ok(());
        let mut touched = BTreeSet::new();
        // At most two passes: pass 0 flushes any failed pending retry (or the
        // current waiting image), and pass 1 flushes a newer confirmed image
        // that was waiting behind a retried pending write.
        for pass in 0..2 {
            let mut offered = false;
            for Waiting { key, .. } in waiting(session) {
                if pass == 1 && self.failed.contains_key(&key) {
                    continue;
                }
                self.offer(session, key)?;
                touched.insert(key);
                offered = true;
            }
            if !offered {
                break;
            }
            while !self.under_way.is_empty() {
                result = result.and(self.receive(session, now)?);
            }
        }
        for key in self.clocks.clone() {
            let skip = matches!(key, SaveKey::Unit(tag) if self.ejected_clock_done.contains(&tag));
            let attached = session
                .saves()
                .is_some_and(|set| set.image(key).is_some() && set.detached(key).is_none());
            if !skip && attached && !touched.contains(&key) {
                let _ = self.send_clock(session, key)?;
            }
        }
        while !self.under_way.is_empty() {
            result = result.and(self.receive(session, now)?);
        }
        result
    }

    /// Stops the thread. The writes under way are finished and answered. What
    /// still waits is not written: [`Self::commit`] does that first.
    pub(crate) fn close(mut self, session: &mut dyn RuntimeSession) -> io::Result<()> {
        let mut result = Ok(());
        while !self.under_way.is_empty() {
            let done = self.receive(session, Duration::ZERO);
            result = result.and(done.and_then(|result| result));
        }
        drop(self.orders);
        let joined = self
            .join
            .join()
            .map_err(|_| io::Error::other("save thread panicked"));
        result.and(joined)
    }

    fn offer(&mut self, session: &mut dyn RuntimeSession, key: SaveKey) -> io::Result<()> {
        let Some(offer) = session.saves().and_then(|set| set.offer(key)) else {
            return Ok(());
        };
        let clock = self.clock_for_offer(session, offer.key, offer.revision, &offer.sidecar);
        self.send(Job {
            key: offer.key,
            write: Some(offer.write),
            memory: Some(offer.image),
            clock,
            keep: offer.keep,
        })
    }

    fn send_clock(&mut self, session: &mut dyn RuntimeSession, key: SaveKey) -> io::Result<bool> {
        let Some(clock) = self.clock(session, key) else {
            return Ok(false);
        };
        self.send(Job {
            key,
            write: None,
            memory: None,
            clock: Some(clock),
            keep: false,
        })?;
        Ok(true)
    }

    fn clock(&self, session: &mut dyn RuntimeSession, key: SaveKey) -> Option<Vec<u8>> {
        if !self.clocks.contains(&key) {
            return None;
        }
        session.save_clock_key(key, utc())
    }

    fn clock_for_offer(
        &self,
        session: &mut dyn RuntimeSession,
        key: SaveKey,
        revision: u64,
        sidecar: &[u8],
    ) -> Option<Vec<u8>> {
        if !self.clocks.contains(&key) {
            return None;
        }
        session.save_clock_key_revision(key, revision, sidecar, utc())
    }

    fn send(&mut self, job: Job) -> io::Result<()> {
        let key = job.key;
        self.orders.send(Order::Write(job)).map_err(worker_gone)?;
        self.under_way.insert(key);
        Ok(())
    }

    /// Waits for one answer and gives its result. The outer error says that the
    /// thread is gone, and then nothing is under way any more.
    fn receive(
        &mut self,
        session: &mut dyn RuntimeSession,
        now: Duration,
    ) -> io::Result<io::Result<()>> {
        match self.replies.recv() {
            Ok(done) => Ok(self.finish(session, done, now)),
            Err(error) => {
                self.under_way.clear();
                Err(worker_gone(error))
            }
        }
    }

    fn finish(
        &mut self,
        session: &mut dyn RuntimeSession,
        Done {
            key,
            write,
            wrote_clock,
            result,
        }: Done,
        now: Duration,
    ) -> io::Result<()> {
        self.under_way.remove(&key);
        let set = session.saves();
        match result {
            Ok(why) => {
                self.failed.remove(&key);
                if let Some(set) = set {
                    if let Some(why) = why {
                        set.detach(key, why);
                    } else {
                        if let Some(write) = write {
                            set.acknowledge(key, write, WriteAck::Complete);
                        }
                        if wrote_clock
                            && let SaveKey::Unit(tag) = key
                            && set.socket_of(tag).is_none()
                        {
                            self.ejected_clock_done.insert(tag);
                        }
                    }
                }
                Ok(())
            }
            Err(error) => {
                if let (Some(set), Some(write)) = (set, write) {
                    set.acknowledge(key, write, WriteAck::Incomplete);
                }
                let failed = self.failed.entry(key).or_insert(Failed {
                    times: 0,
                    retry_at: now,
                });
                let pause = RETRY * (1_u32 << failed.times.min(6)).min(60);
                failed.retry_at = now.saturating_add(pause);
                failed.times = failed.times.saturating_add(1);
                Err(error)
            }
        }
    }
}

fn waiting(session: &mut dyn RuntimeSession) -> Vec<Waiting> {
    session
        .saves()
        .map(|set| set.waiting().collect())
        .unwrap_or_default()
}

fn report(result: io::Result<()>, events: &EventSender) {
    if let Err(error) = result {
        events.send(Event::SaveFailed(error));
    }
}

/// Tells the player which media no longer go to their files.
pub(crate) fn publish_notices(session: &mut dyn RuntimeSession, events: &EventSender) {
    while let Some(notice) = session.saves().and_then(SaveSet::take_notice) {
        events.send(Event::SaveDetached(notice));
    }
}

/// The host's time for a clock part, in seconds since 1970.
pub(crate) fn utc() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests;
