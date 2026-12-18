// SPDX-License-Identifier: MPL-2.0
//! The host files of the Neo Geo Pocket save store (ADR-0019 "One host
//! writer"; the protocol itself is `top_core::ngp::persist`).
//!
//! One directory holds the immutable members and the single manifest. Every
//! member and the manifest are replaced atomically (stage, sync, rename, sync
//! the directory). A lock file at a stable inode serializes the processes
//! that share the directory, the way the Neo Geo CD card does (ADR-0016). No
//! wall clock is read here: the anchor of an image is the host time the
//! session captured with it.
use crate::atomic_replace;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
use top_core::ngp::{
    BootError, Cartridge, Model,
    persist::{FileError, Files, Job, LoadError, Loaded, Outcome, Store},
};

/// The store directory under a data root, independent of title, BIOS and model.
#[must_use]
pub fn ngp_store_dir(root: &Path) -> PathBuf {
    root.join("ngp-saves")
}

const LOCK_NAME: &str = "ngp-saves.lock";

/// The directory behind the store protocol.
pub struct FsFiles {
    dir: PathBuf,
    lock: File,
}

impl FsFiles {
    /// Open or create the store directory and its lock file.
    ///
    /// # Errors
    /// The directory or the lock file could not be created.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK_NAME))?;
        Ok(Self { dir, lock })
    }

    fn path(&self, name: &str) -> Result<PathBuf, FileError> {
        // The protocol only produces plain names. Refuse anything else.
        if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
            return Err(FileError::new(format!("invalid store file name {name:?}")));
        }
        Ok(self.dir.join(name))
    }
}

fn at(path: &Path, error: &io::Error) -> FileError {
    FileError::new(format!("{}: {error}", path.display()))
}

#[cfg(any(unix, windows))]
fn lock_exclusive(file: &File) -> io::Result<()> {
    fs2::FileExt::lock_exclusive(file)
}

#[cfg(any(unix, windows))]
fn unlock(file: &File) -> io::Result<()> {
    fs2::FileExt::unlock(file)
}

#[cfg(not(any(unix, windows)))]
fn lock_exclusive(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(any(unix, windows)))]
fn unlock(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

impl Files for FsFiles {
    fn lock(&mut self) -> Result<(), FileError> {
        lock_exclusive(&self.lock).map_err(|e| at(&self.dir.join(LOCK_NAME), &e))
    }

    fn unlock(&mut self) {
        let _ = unlock(&self.lock);
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, FileError> {
        let path = self.path(name)?;
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(at(&path, &e)),
        }
    }

    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError> {
        let path = self.path(name)?;
        atomic_replace(&path, bytes).map_err(|e| at(&path, &e))
    }

    fn remove(&mut self, name: &str) -> Result<(), FileError> {
        let path = self.path(name)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(at(&path, &e)),
        }
    }

    fn list(&mut self) -> Result<Vec<String>, FileError> {
        let entries = fs::read_dir(&self.dir).map_err(|e| at(&self.dir, &e))?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| at(&self.dir, &e))?;
            if let Some(name) = entry.file_name().to_str() {
                names.push(name.to_owned());
            }
        }
        Ok(names)
    }
}

/// Why a store load did not produce the members of a boot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NgpLoadError {
    /// The cartridge fits no flash profile, so it has no save key. Retrying
    /// cannot help: the content is the problem, never the store.
    Cartridge(BootError),
    /// The store was refused as corrupt, or a read failed. A transport failure
    /// can be retried.
    Store(LoadError),
}

/// The store of one data root.
pub struct NgpStore {
    store: Store<FsFiles>,
}

impl NgpStore {
    /// # Errors
    /// The directory or its lock file could not be created.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            store: Store::new(FsFiles::open(dir)?),
        })
    }

    /// The profile of `model` and the flash save of `cartridge`, still sealed.
    ///
    /// # Errors
    /// A cartridge that fits no flash profile ([`NgpLoadError::Cartridge`]),
    /// a corrupt store, which is left untouched, or a failed read
    /// ([`NgpLoadError::Store`]).
    pub fn load(
        &mut self,
        model: Model,
        cartridge: Option<&Cartridge>,
    ) -> Result<Loaded, NgpLoadError> {
        let key = top_session::ngp_cartridge_key(cartridge).map_err(|error| match error {
            top_session::NgpOpenError::Cartridge(error) => NgpLoadError::Cartridge(error),
            _ => NgpLoadError::Cartridge(BootError::Cartridge),
        })?;
        self.store
            .load(model as u8, key)
            .map_err(NgpLoadError::Store)
    }

    /// Run one writer job through the store.
    pub fn publish(&mut self, job: &Job) -> Outcome {
        Outcome::of(&self.store.commit(&job.commit()))
    }
}

/// What the worker thread reports for a job.
pub type Reply = (u64, Outcome);

/// The store behind a thread, so the core thread never waits on a disk. The
/// writer stays on the core thread: it queues [`Job`]s here and applies each
/// [`Reply`] with `Writer::complete`.
pub struct NgpWorker {
    requests: Sender<Job>,
    pub replies: Receiver<Reply>,
    join: thread::JoinHandle<()>,
}

impl NgpWorker {
    /// Start the worker for an opened store. The core thread is unparked after
    /// every reply, like the other save workers.
    ///
    /// # Errors
    /// The thread could not be started.
    pub fn start(mut store: NgpStore) -> io::Result<Self> {
        let (requests, jobs) = mpsc::channel::<Job>();
        let (results, replies) = mpsc::channel();
        let core = thread::current();
        let join = thread::Builder::new()
            .name("top-ngp-save-io".into())
            .spawn(move || {
                for job in jobs {
                    let outcome = store.publish(&job);
                    if results.send((job.id, outcome)).is_err() {
                        break;
                    }
                    core.unpark();
                }
            })?;
        Ok(Self {
            requests,
            replies,
            join,
        })
    }

    /// Queue a job. Offer the same job again after a transient failure.
    ///
    /// # Errors
    /// The worker is gone.
    pub fn submit(&self, job: Job) -> io::Result<()> {
        self.requests
            .send(job)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "save worker disconnected"))
    }

    /// Finish the queued jobs and stop the thread.
    ///
    /// # Errors
    /// The thread panicked.
    pub fn close(self) -> io::Result<()> {
        drop(self.requests);
        self.join
            .join()
            .map_err(|_| io::Error::other("save worker panicked"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };
    use top_core::ngp::Backup;
    use top_core::ngp::persist::{Capture, CartBody, Expected, ProfileBody, Pumped, Writer};

    fn capture(fill: u8) -> Capture {
        Capture {
            profile: ProfileBody {
                model: 1,
                anchor: 99,
                work: vec![fill; 0x3000],
                shared: vec![fill; 0x1000],
                rtc: Backup {
                    control: 1,
                    fields: [0x24, 0x06, 0x15, 0x10, 0x29, 0x59, 3],
                    alarm: [0; 4],
                    selected: 0,
                    line: false,
                    phase: 0,
                },
            },
            cart: Some(CartBody {
                key: [7; 32],
                body: vec![fill; 9],
            }),
        }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_commit_is_durable_across_reopen_and_leaves_no_staging_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = Writer::new(Expected::default(), None);
        let mut store = Store::new(FsFiles::open(dir.path()).unwrap());
        writer.confirm(10, capture(1));
        assert_eq!(writer.pump(&mut store), Ok(Pumped::Committed));
        writer.confirm(20, capture(2));
        assert_eq!(writer.pump(&mut store), Ok(Pumped::Committed));
        drop(store);
        let names = files(dir.path());
        assert!(names.contains(&"ngp-saves.manifest".to_owned()));
        assert!(
            names
                .iter()
                .all(|n| !n.contains("tmp") && !n.starts_with('.')),
            "{names:?}"
        );
        // A fresh handle reads what the first one published.
        let mut again = Store::new(FsFiles::open(dir.path()).unwrap());
        let loaded = again.load(1, Some([7; 32])).unwrap();
        let (body, generation) = ProfileBody::open(&loaded.profile.unwrap()).unwrap();
        assert_eq!((body, generation), (capture(2).profile, 2));
        assert_eq!(
            loaded.expected,
            Expected {
                profile: 2,
                cart: 2
            }
        );
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn the_lock_serializes_two_handles() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = FsFiles::open(dir.path()).unwrap();
        first.lock().unwrap();
        let got = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&got);
        let path = dir.path().to_path_buf();
        let waiter = thread::spawn(move || {
            let mut second = FsFiles::open(&path).unwrap();
            second.lock().unwrap();
            flag.store(true, Ordering::SeqCst);
            second.unlock();
        });
        thread::sleep(Duration::from_millis(150));
        assert!(!got.load(Ordering::SeqCst), "the second handle waits");
        first.unlock();
        waiter.join().unwrap();
        assert!(got.load(Ordering::SeqCst));
    }

    #[test]
    fn two_processes_worth_of_writers_conflict_on_the_shared_heads() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Store::new(FsFiles::open(dir.path()).unwrap());
        let mut b = Store::new(FsFiles::open(dir.path()).unwrap());
        let mut wa = Writer::new(Expected::default(), None);
        let mut wb = Writer::new(Expected::default(), None);
        wa.confirm(1, capture(1));
        wb.confirm(1, capture(2));
        assert_eq!(wa.pump(&mut a), Ok(Pumped::Committed));
        assert_eq!(wb.pump(&mut b), Ok(Pumped::Detached));
        assert!(wb.detached());
        let loaded = b.load(1, Some([7; 32])).unwrap();
        assert_eq!(
            ProfileBody::open(&loaded.profile.unwrap()).unwrap().0,
            capture(1).profile
        );
    }

    #[test]
    fn a_damaged_member_recovers_the_previous_publication_with_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(FsFiles::open(dir.path()).unwrap());
        let mut writer = Writer::new(Expected::default(), None);
        for (cut, fill) in [(1, 1), (2, 2)] {
            writer.confirm(cut, capture(fill));
            assert_eq!(writer.pump(&mut store), Ok(Pumped::Committed));
        }
        let victim = files(dir.path())
            .into_iter()
            .find(|n| n.starts_with("profile-") && n.contains("0000000000000002"))
            .unwrap();
        let mut bytes = fs::read(dir.path().join(&victim)).unwrap();
        bytes[40] ^= 0x10;
        fs::write(dir.path().join(&victim), bytes).unwrap();
        let loaded = store.load(1, Some([7; 32])).unwrap();
        assert_eq!(loaded.warnings.len(), 2);
        assert_eq!(
            ProfileBody::open(&loaded.profile.unwrap()).unwrap().0,
            capture(1).profile
        );
        // Everything unusable is refused without touching the files.
        let before = files(dir.path());
        for name in before.iter().filter(|n| n.starts_with("profile-")) {
            fs::write(dir.path().join(name), b"damaged").unwrap();
        }
        assert_eq!(store.load(1, None), Err(LoadError::Corrupt));
        assert_eq!(files(dir.path()), before);
    }

    #[test]
    fn the_worker_publishes_jobs_off_the_core_thread() {
        let dir = tempfile::tempdir().unwrap();
        let worker = NgpWorker::start(NgpStore::open(dir.path()).unwrap()).unwrap();
        let mut writer = Writer::new(Expected::default(), None);
        writer.confirm(5, capture(3));
        let job = writer.next_job().unwrap().clone();
        worker.submit(job.clone()).unwrap();
        let (id, outcome) = worker
            .replies
            .recv_timeout(Duration::from_secs(30))
            .unwrap();
        assert_eq!(id, job.id);
        assert!(writer.complete(id, outcome));
        assert_eq!(
            writer.expected(),
            Expected {
                profile: 1,
                cart: 1
            }
        );
        worker.close().unwrap();
        // A second writer built from the loaded heads continues the chain.
        let mut store = NgpStore::open(dir.path()).unwrap();
        let loaded = store.load(Model::Ngpc, None).unwrap();
        assert_eq!(loaded.expected.profile, 1);
        assert!(loaded.profile.is_some());
    }

    #[test]
    fn names_with_separators_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = FsFiles::open(dir.path()).unwrap();
        for name in ["", "..", "a/b", "a\\b"] {
            assert!(files.replace(name, b"x").is_err(), "{name:?}");
            assert!(files.read(name).is_err());
        }
    }
}
