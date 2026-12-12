// SPDX-License-Identifier: MPL-2.0
//! Host-only protection when the selected timeline replaces a regional battery file.
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn preserve(path: &Path, restored: &[u8]) -> io::Result<()> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    preserve_at(path, restored, stamp)
}

fn preserve_at(path: &Path, restored: &[u8], mut stamp: u128) -> io::Result<()> {
    let current = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if current == restored {
        return Ok(());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let directory = path
        .parent()
        .ok_or(io::ErrorKind::InvalidInput)?
        .join("backups");
    fs::create_dir_all(&directory)?;
    if let Some((latest, _)) = backups(&directory, stem)?.last() {
        // A backwards host-clock adjustment must not immediately prune this copy.
        stamp = stamp.max(latest.checked_add(1).ok_or(io::ErrorKind::InvalidData)?);
    }
    loop {
        let backup = directory.join(format!("{stem}.{stamp:039}.brm"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
        {
            Ok(mut file) => {
                // On an incomplete copy leave the original in place and discard the copy.
                if let Err(error) = file.write_all(&current).and_then(|()| file.sync_all()) {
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
    let backups = backups(&directory, stem)?;
    for (_, old) in backups.iter().take(backups.len().saturating_sub(10)) {
        fs::remove_file(old)?;
    }
    crate::io_worker::sync_dir(&directory)
}

fn backups(directory: &Path, stem: &str) -> io::Result<Vec<(u128, std::path::PathBuf)>> {
    let prefix = format!("{stem}.");
    let mut images = fs::read_dir(directory)?
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path();
            let digits = path
                .file_name()?
                .to_str()?
                .strip_prefix(&prefix)?
                .strip_suffix(".brm")?;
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
