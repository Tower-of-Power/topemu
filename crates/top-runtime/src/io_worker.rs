// SPDX-License-Identifier: MPL-2.0
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use top_core::pcfx::PcfxSaveStore;

mod ngcd_card;
pub(crate) use ngcd_card::CardConflict;
use ngcd_card::ProfileCard;
pub use ngcd_card::{ngcd_card_is_blank, save_prepared_ngcd_card_if_blank};

enum SaveSource {
    None,
    Regular,
    A7800Battery,
    ProfileCard,
    PcfxBackup(PcfxSaveStore),
    Jag(usize),
    Pce(usize),
    Pcb(usize),
}

pub(crate) struct SaveWorker {
    requests: Sender<Job>,
    pub(crate) replies: Receiver<Reply>,
    join: thread::JoinHandle<()>,
    pub(crate) pcb: bool,
}

pub(crate) type Image = (u64, Vec<u8>);
enum Job {
    Full(Image, Vec<(PathBuf, Vec<u8>)>, bool),
    Pcb(top_session::PcbBatteryWrite),
}
pub(crate) type Reply = (u64, io::Result<()>);

impl SaveWorker {
    pub(crate) fn start(path: PathBuf) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::Regular, atomic_replace)
    }

    pub(crate) fn start_a7800_battery(path: PathBuf) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::A7800Battery, atomic_replace)
    }

    pub(crate) fn start_profile_card(path: PathBuf) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::ProfileCard, atomic_replace)
    }

    pub(crate) fn start_pcfx_backup(
        path: PathBuf,
        store: PcfxSaveStore,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::PcfxBackup(store), atomic_replace)
    }

    pub(crate) fn start_pce(path: PathBuf, length: usize) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::Pce(length), atomic_replace)
    }

    pub(crate) fn start_jag(path: PathBuf, len: usize) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::Jag(len), atomic_replace)
    }

    pub(crate) fn start_pcb(path: PathBuf, capacity: usize) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::Pcb(capacity), atomic_replace)
    }

    pub(crate) fn start_writing(path: PathBuf) -> io::Result<Self> {
        Self::start_impl(path, SaveSource::None, atomic_replace).map(|(worker, _)| worker)
    }

    #[cfg(test)]
    pub(crate) fn start_with(
        path: PathBuf,
        replace: impl FnMut(&Path, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::Regular, replace)
    }

    #[cfg(test)]
    pub(crate) fn start_pcb_with(
        path: PathBuf,
        capacity: usize,
        replace: impl FnMut(&Path, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::start_impl(path, SaveSource::Pcb(capacity), replace)
    }

    fn start_impl(
        path: PathBuf,
        source: SaveSource,
        mut replace: impl FnMut(&Path, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        let (initial_tx, initial_rx) = mpsc::sync_channel(0);
        let (requests, jobs) = mpsc::channel::<Job>();
        let (results, replies) = mpsc::channel();
        let core = thread::current();
        let pcb = matches!(source, SaveSource::Pcb(_));
        let join = thread::Builder::new()
            .name("top-save-io".into())
            .spawn(move || {
                let mut card = None;
                let mut battery = None;
                // Keep the lock across atomic replacement of the battery file.
                let mut _pcb_lock = None;
                let mut pcb_image = None;
                let initial = match source {
                    SaveSource::None => Ok(None),
                    SaveSource::Regular => read_optional(&path),
                    SaveSource::A7800Battery => open_a7800_battery(&path, &mut battery),
                    SaveSource::ProfileCard => ProfileCard::open(&path).map(|(store, bytes)| {
                        card = Some(store);
                        bytes
                    }),
                    SaveSource::PcfxBackup(store) => {
                        ProfileCard::open_pcfx(&path, store).map(|(writer, bytes)| {
                            card = Some(writer);
                            bytes
                        })
                    }
                    SaveSource::Jag(len) => ProfileCard::open_sized(&path, len, |found| {
                        format!("Jaguar save length: {found} (expected {len})")
                    })
                    .map(|(store, bytes)| {
                        card = Some(store);
                        bytes
                    }),
                    SaveSource::Pce(length) => open_pce(&path, length).map(|(store, bytes)| {
                        card = Some(store);
                        bytes
                    }),
                    SaveSource::Pcb(capacity) => lock_pcb(&path).and_then(|lock| {
                        _pcb_lock = Some(lock);
                        let initial = read_pcb(&path, capacity)?;
                        // Own a normalized image on the worker. Requests send
                        // only guest-written pages, including on retry.
                        let mut image = initial.clone().unwrap_or_default();
                        image.resize(capacity, 0xff);
                        pcb_image = Some(image);
                        Ok(initial)
                    }),
                };
                let initial = initial.map_err(|error| at_path(&path, error));
                let ready = initial.is_ok();
                if initial_tx.send(initial).is_err() || !ready {
                    return;
                }
                for job in jobs {
                    let (id, result) = match job {
                        Job::Full((id, bytes), extra, backup) => {
                            let result = if let Some(battery) = &mut battery {
                                battery.commit(&bytes)
                            } else {
                                write_full(
                                    &path,
                                    &bytes,
                                    extra,
                                    backup,
                                    card.as_mut(),
                                    &mut replace,
                                )
                            };
                            (id, result)
                        }
                        Job::Pcb(write) => {
                            let image = pcb_image.as_mut().expect("PCB save worker");
                            for page in write.pages {
                                image[page.offset..page.offset + page.bytes.len()]
                                    .copy_from_slice(&page.bytes);
                            }
                            (write.id, replace(&path, image))
                        }
                    };
                    let result = result.map_err(|e| at_path(&path, e));
                    if results.send((id, result)).is_err() {
                        break;
                    }
                    core.unpark();
                }
            })?;
        let initial = initial_rx.recv().map_err(worker_gone)?;
        match initial {
            Ok(bytes) => Ok((
                Self {
                    requests,
                    replies,
                    join,
                    pcb,
                },
                bytes,
            )),
            Err(error) => {
                let _ = join.join();
                Err(error)
            }
        }
    }

    pub(crate) fn write(&self, image: Image) -> io::Result<()> {
        self.write_files(image, Vec::new())
    }

    pub(crate) fn write_files(
        &self,
        image: Image,
        extra: Vec<(PathBuf, Vec<u8>)>,
    ) -> io::Result<()> {
        self.requests
            .send(Job::Full(image, extra, false))
            .map_err(worker_gone)
    }

    pub(crate) fn write_bram(&self, image: Image, backup: bool) -> io::Result<()> {
        self.requests
            .send(Job::Full(image, Vec::new(), backup))
            .map_err(worker_gone)
    }

    pub(crate) fn write_pcb(&self, write: top_session::PcbBatteryWrite) -> io::Result<()> {
        self.requests.send(Job::Pcb(write)).map_err(worker_gone)
    }

    pub(crate) fn close(self) -> io::Result<()> {
        drop(self.requests);
        self.join
            .join()
            .map_err(|_| io::Error::other("save worker panicked"))
    }
}

fn write_full(
    path: &Path,
    bytes: &[u8],
    extra: Vec<(PathBuf, Vec<u8>)>,
    backup: bool,
    card: Option<&mut ProfileCard>,
    mut replace: impl FnMut(&Path, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    // No-disc launches may have a fresh data root.
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    for (path, image) in extra {
        replace(&path, &image).map_err(|error| at_path(&path, error))?;
    }
    if backup {
        crate::bram_backup::preserve(path, bytes)?;
    }
    if let Some(card) = card {
        card.replace(path, bytes, replace)
    } else {
        replace(path, bytes)
    }
}

pub(crate) fn lock_pcb(path: &Path) -> io::Result<File> {
    lock_battery(path, "This RAM cartridge battery is already mounted.")
}

fn lock_battery(path: &Path, busy: &'static str) -> io::Result<File> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("ram.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            io::Error::new(error.kind(), busy)
        } else {
            error
        }
    })?;
    Ok(lock)
}

fn read_pcb(path: &Path, capacity: usize) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(capacity as u64).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// Exclusive, generation-checked writes to one Atari 7800 battery-backed store.
pub struct A7800BatteryFile {
    path: PathBuf,
    _lock: File,
    base: Option<Vec<u8>>,
}

impl A7800BatteryFile {
    /// # Errors
    /// Reports locked storage and initial read errors.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let lock = lock_battery(
            &path,
            "This Atari 7800 battery-backed store is already mounted.",
        )?;
        let base = Self::read(&path)?;
        Ok(Self {
            path,
            _lock: lock,
            base,
        })
    }

    #[must_use]
    pub fn initial(&self) -> Option<&[u8]> {
        self.base.as_deref()
    }

    /// # Errors
    /// Reports competing external changes or a failed atomic replacement.
    pub fn commit(&mut self, bytes: &[u8]) -> io::Result<()> {
        let current = Self::read(&self.path)?;
        if current.as_deref() == Some(bytes) {
            // A retry can see a rename from an attempt whose directory sync failed.
            let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
            sync_dir(parent)?;
        } else {
            if current != self.base {
                return Err(io::Error::other(
                    "Atari 7800 battery-backed store changed on disk",
                ));
            }
            atomic_replace(&self.path, bytes)?;
        }
        self.base = Some(bytes.to_vec());
        Ok(())
    }

    fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(32_769).read_to_end(&mut bytes)?;
        if bytes.len() > 32_768 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Atari 7800 save image exceeds the 32 KiB limit",
            ));
        }
        Ok(Some(bytes))
    }
}

fn open_a7800_battery(
    path: &Path,
    battery: &mut Option<A7800BatteryFile>,
) -> io::Result<Option<Vec<u8>>> {
    let store = battery.insert(A7800BatteryFile::open(path.to_owned())?);
    Ok(store.initial().map(<[u8]>::to_vec))
}

pub(crate) fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn read_pce_primary(path: &Path, length: usize) -> io::Result<Option<Vec<u8>>> {
    open_pce(path, length)
        .map(|(_, image)| image)
        .map_err(|error| at_path(path, error))
}

fn open_pce(path: &Path, length: usize) -> io::Result<(ProfileCard, Option<Vec<u8>>)> {
    ProfileCard::open_sized(path, length, |found| {
        format!("PC Engine save must be {length} bytes, got {found}")
    })
}

pub(crate) fn card_conflict(error: &io::Error) -> Option<&CardConflict> {
    error
        .get_ref()
        .and_then(|error| error.downcast_ref::<SaveIoError>())
        .and_then(|error| error.source.get_ref())
        .and_then(|error| error.downcast_ref::<CardConflict>())
}

pub(crate) fn worker_gone<T>(_: T) -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "save worker disconnected")
}

/// Commit a complete host file by replacing it with a sibling temporary file.
///
/// # Errors
/// Returns write, sync, or rename errors from the host filesystem.
pub fn atomic_replace(path: &Path, image: &[u8]) -> io::Result<()> {
    replace_with(path, |file| file.write_all(image))
}

pub(crate) fn replace_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let original = match fs::metadata(path) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if original.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let (temp, mut file) = temp_file(parent, name, &options)?;
    write(&mut file)?;
    if let Some(original) = original {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, fchown};
            let created = file.metadata()?;
            // Try separately: an unprivileged writer may restore the group
            // even when it cannot give the replacement to another owner.
            if original.gid() != created.gid() {
                let _ = fchown(&file, None, Some(original.gid()));
            }
            if original.uid() != created.uid() {
                let _ = fchown(&file, Some(original.uid()), None);
            }
        }
        // Writing or changing ownership may clear set-ID bits.
        file.set_permissions(original.permissions())?;
    }
    file.sync_all()?;
    drop(file);
    fs::rename(&temp.0, path)?;
    sync_dir(parent)
}

/// Make the rename itself durable. On POSIX systems a rename is recorded in
/// the directory, which needs its own fsync; until then a power cut can bring
/// back the old name. Windows has no portable way to open a directory for that
/// and replaces through `MoveFileEx`, so it skips this step.
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
pub(crate) const fn sync_dir(_: &Path) -> io::Result<()> {
    Ok(())
}

struct TempPath(PathBuf);

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn temp_file(parent: &Path, name: &OsStr, options: &OpenOptions) -> io::Result<(TempPath, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut basename = OsString::from(".");
        basename.push(name);
        basename.push(format!(".{}.{id}.tmp", std::process::id()));
        let path = parent.join(basename);
        match options.open(&path) {
            Ok(file) => return Ok((TempPath(path), file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[derive(Debug)]
struct SaveIoError {
    path: PathBuf,
    source: io::Error,
}
impl std::fmt::Display for SaveIoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.source)
    }
}
impl std::error::Error for SaveIoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}
pub(crate) fn at_path(path: &Path, source: io::Error) -> io::Error {
    if save_error_path(&source).is_some() {
        return source;
    }
    io::Error::new(
        source.kind(),
        SaveIoError {
            path: path.into(),
            source,
        },
    )
}
/// File whose battery write failed, when supplied by the save worker.
#[must_use]
pub fn save_error_path(error: &io::Error) -> Option<&Path> {
    error
        .get_ref()?
        .downcast_ref::<SaveIoError>()
        .map(|error| error.path.as_path())
}

#[cfg(test)]
mod pins;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a7800_battery_checks_ownership_and_the_confirmed_base() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("battery.ram");
        let first = [0xff; 2048];
        let second = [0x34; 2048];
        fs::write(&path, first).unwrap();
        let mut store = A7800BatteryFile::open(path.clone()).unwrap();
        assert_eq!(store.initial(), Some(first.as_slice()));
        assert!(A7800BatteryFile::open(path.clone()).is_err());
        store.commit(&second).unwrap();
        store.commit(&second).unwrap();
        fs::write(&path, first).unwrap();
        assert!(store.commit(&[0x12; 2048]).is_err());
        assert_eq!(fs::read(path).unwrap(), first);
    }

    #[test]
    fn pcfx_writer_retries_a_failed_image_replace_after_reserving_its_generation() {
        let scratch = tempfile::tempdir().unwrap();
        let store = PcfxSaveStore::Internal;
        let path = scratch
            .path()
            .join(top_session::pcfx_backup_filename(store));
        let mut fail = true;
        let (worker, initial) = SaveWorker::start_impl(
            path.clone(),
            SaveSource::PcfxBackup(store),
            move |destination, image| {
                if std::mem::take(&mut fail) {
                    return Err(io::Error::from(io::ErrorKind::PermissionDenied));
                }
                atomic_replace(destination, image)
            },
        )
        .unwrap();
        assert!(initial.is_none());

        worker.write((1, vec![1; store.capacity()])).unwrap();
        let (id, result) = worker
            .replies
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(id, 1);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(!path.exists());
        assert_eq!(
            fs::read(path.with_extension("bkp.generation")).unwrap(),
            1u64.to_le_bytes()
        );

        let latest = vec![2; store.capacity()];
        worker.write((2, latest.clone())).unwrap();
        let (id, result) = worker
            .replies
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(id, 2);
        result.unwrap();
        worker.close().unwrap();
        assert_eq!(fs::read(path).unwrap(), latest);
    }
}
