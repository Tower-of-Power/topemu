// SPDX-License-Identifier: MPL-2.0
//! Whether the console window opens. Kept beside the folders of the
//! programs' settings on this machine, and not in the data folder: that one
//! can be in a cloud and take long to answer, which is what the console has
//! to show.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};

const FILE: &str = "topemu-console.toml";

#[derive(Deserialize, Serialize)]
struct Stored {
    enabled: bool,
}

static WANTED: Mutex<Option<bool>> = Mutex::new(None);

fn file() -> io::Result<PathBuf> {
    Ok(crate::desktop::config_parent()?.join(FILE))
}

/// On, unless the file says otherwise. The file is read once.
pub(crate) fn wanted() -> bool {
    *WANTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(|| cfg!(test) || file().map_or(true, |file| read(&file)))
}

pub(super) fn save(enabled: bool) -> io::Result<()> {
    *WANTED.lock().unwrap_or_else(PoisonError::into_inner) = Some(enabled);
    if cfg!(test) {
        return Ok(());
    }
    write(&file()?, enabled)
}

pub(super) fn read(file: &Path) -> bool {
    fs::read_to_string(file)
        .ok()
        .and_then(|text| toml::from_str::<Stored>(&text).ok())
        .is_none_or(|stored| stored.enabled)
}

pub(super) fn write(file: &Path, enabled: bool) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(
        file,
        toml::to_string(&Stored { enabled }).map_err(io::Error::other)?,
    )
}
