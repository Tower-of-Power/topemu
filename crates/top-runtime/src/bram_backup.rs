// SPDX-License-Identifier: MPL-2.0
//! Host-only protection when the selected timeline replaces a regional battery file.
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Copies kept of one file, and of one above [`LARGE`].
const COPIES: usize = 10;
const LARGE_COPIES: usize = 3;
const LARGE: usize = 1 << 20;

pub(crate) fn preserve(path: &Path, restored: &[u8]) -> io::Result<()> {
    preserve_at(path, restored, now()?)
}

/// Copies what a declared save medium's file holds, before it is replaced
/// (ADR-0070 B3). The copy has the extension of the file.
pub(crate) fn copy(path: &Path, current: &[u8]) -> io::Result<()> {
    copy_at(path, current, now()?)
}

fn copy_at(path: &Path, current: &[u8], stamp: u128) -> io::Result<()> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let copies = if current.len() > LARGE {
        LARGE_COPIES
    } else {
        COPIES
    };
    set_aside(path, current, extension, copies, stamp)
}

fn now() -> io::Result<u128> {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    Ok(since.as_nanos())
}

fn preserve_at(path: &Path, restored: &[u8], stamp: u128) -> io::Result<()> {
    let current = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if current == restored {
        return Ok(());
    }
    set_aside(path, &current, "brm", COPIES, stamp)
}

fn set_aside(
    path: &Path,
    current: &[u8],
    extension: &str,
    copies: usize,
    mut stamp: u128,
) -> io::Result<()> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let directory = path
        .parent()
        .ok_or(io::ErrorKind::InvalidInput)?
        .join("backups");
    fs::create_dir_all(&directory)?;
    if let Some((latest, _)) = backups(&directory, stem, extension)?.last() {
        // A backwards host-clock adjustment must not immediately prune this copy.
        stamp = stamp.max(latest.checked_add(1).ok_or(io::ErrorKind::InvalidData)?);
    }
    loop {
        let backup = directory.join(format!("{stem}.{stamp:039}.{extension}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
        {
            Ok(mut file) => {
                // On an incomplete copy leave the original in place and discard the copy.
                if let Err(error) = file.write_all(current).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(backup);
                    return Err(error);
                }
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                stamp = stamp.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
            }
            Err(error) => return Err(error),
        }
    }
    crate::io_worker::sync_dir(&directory)?;
    crate::io_worker::sync_dir(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let backups = backups(&directory, stem, extension)?;
    for (_, old) in backups.iter().take(backups.len().saturating_sub(copies)) {
        fs::remove_file(old)?;
    }
    crate::io_worker::sync_dir(&directory)
}

fn backups(
    directory: &Path,
    stem: &str,
    extension: &str,
) -> io::Result<Vec<(u128, std::path::PathBuf)>> {
    let (prefix, suffix) = (format!("{stem}."), format!(".{extension}"));
    let mut images = fs::read_dir(directory)?
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path();
            let digits = path
                .file_name()?
                .to_str()?
                .strip_prefix(&prefix)?
                .strip_suffix(&suffix)?;
            if digits.len() != 39 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some((digits.parse().ok()?, path))
        })
        .collect::<Vec<_>>();
    images.sort();
    Ok(images)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn differing_images_keep_ten_backups_per_region() {
        let dir = crate::tests::Scratch::new();
        let usa = dir.0.join("mega-cd-usa.brm");
        let jap = dir.0.join("mega-cd-japan.brm");
        preserve_at(&usa, &[0; 8192], 0).unwrap();
        assert!(!dir.0.join("backups").exists());
        fs::write(&usa, [1; 8192]).unwrap();
        preserve_at(&usa, &[1; 8192], 0).unwrap();
        assert!(!dir.0.join("backups").exists());
        fs::write(&jap, [42; 8192]).unwrap();
        preserve_at(&jap, &[0; 8192], 0).unwrap();
        for stamp in 0..12u8 {
            fs::write(&usa, [stamp; 8192]).unwrap();
            preserve_at(&usa, &[99; 8192], u128::from(stamp)).unwrap();
        }
        let backups = dir.0.join("backups");
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 11);
        assert_eq!(
            fs::read(backups.join(format!("mega-cd-usa.{:039}.brm", 2))).unwrap(),
            [2; 8192]
        );
        assert_eq!(
            fs::read(backups.join(format!("mega-cd-japan.{:039}.brm", 0))).unwrap(),
            [42; 8192]
        );
        // Same timestamp must never overwrite an existing backup.
        preserve_at(&usa, &[99; 8192], 11).unwrap();
        assert_eq!(
            fs::read(backups.join(format!("mega-cd-usa.{:039}.brm", 12))).unwrap(),
            [11; 8192]
        );
        fs::write(&usa, [12; 8192]).unwrap();
        preserve_at(&usa, &[99; 8192], 0).unwrap();
        assert_eq!(
            fs::read(backups.join(format!("mega-cd-usa.{:039}.brm", 13))).unwrap(),
            [12; 8192]
        );
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 11);
    }
    #[test]
    fn a_large_file_keeps_three_copies_and_each_extension_its_own() {
        let dir = crate::tests::Scratch::new();
        let large = vec![1; LARGE + 1];
        let path = dir.0.join("console-flash-a.sav");
        copy_at(&dir.0.join("console-flash-a.rtc"), &[7; 4], 0).unwrap();
        for stamp in 0..5 {
            copy_at(&path, &large, stamp).unwrap();
        }
        let copies = |extension: &str| {
            backups(&dir.0.join("backups"), "console-flash-a", extension)
                .unwrap()
                .into_iter()
                .map(|(stamp, _)| stamp)
                .collect::<Vec<_>>()
        };
        assert_eq!(copies("sav"), [2, 3, 4]);
        assert_eq!(copies("rtc"), [0]);
        for stamp in 5..20 {
            copy_at(&path, &large[1..], stamp).unwrap();
        }
        assert_eq!(copies("sav"), (10..20).collect::<Vec<_>>());
    }
    #[test]
    fn failed_backup_refuses_the_save_and_names_the_regional_file() {
        let dir = crate::tests::Scratch::new();
        let path = dir.0.join("mega-cd-usa.brm");
        fs::write(&path, [1; 8192]).unwrap();
        fs::write(dir.0.join("backups"), b"blocked").unwrap();
        let worker = crate::io_worker::SaveWorker::start_writing(path.clone()).unwrap();
        worker.write_bram((0, vec![2; 8192]), true).unwrap();
        let error = worker.replies.recv().unwrap().1.unwrap_err();
        assert_eq!(crate::save_error_path(&error), Some(path.as_path()));
        assert!(error.to_string().contains("mega-cd-usa.brm"));
        assert_eq!(fs::read(&path).unwrap(), [1; 8192]);
        worker.close().unwrap();
    }
}
