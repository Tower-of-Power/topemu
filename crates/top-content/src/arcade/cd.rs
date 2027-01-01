// SPDX-License-Identifier: MPL-2.0
//! The CD-ROM of a set whose board has a drive. The image is only read, and
//! its sectors come from it while the machine runs.

use super::{Error, Resolved};
use crate::disc::{ImportOptions, StreamOptions, stream_disc};
use std::path::Path;
use top_core::{
    CdMedia,
    arcade::{ChdKind, DriverRegistry},
};

/// Open the CD-ROM of a set. `None` for a set without one. This reads the whole
/// disc for its identity, unless `cache` has it from an earlier start. Call it
/// only to start the set.
///
/// # Errors
/// A disc that is absent, or that cannot be read as a CD-ROM.
pub fn open(
    registry: &DriverRegistry,
    set: &Resolved,
    cache: Option<&Path>,
) -> Result<Option<CdMedia>, Error> {
    let layout = registry.resolve(set.game.set)?;
    let cd = layout
        .disks
        .iter()
        .find(|entry| entry.kind == ChdKind::CdRom);
    let Some(entry) = cd else {
        return Ok(None);
    };
    let path = set
        .disks
        .iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem == entry.name))
        .ok_or(Error::MissingDisk(entry.name))?;
    let streaming = StreamOptions {
        cache_dir: cache.map(Path::to_owned),
        ..StreamOptions::default()
    };
    let disc = stream_disc(path, &ImportOptions::new(), &streaming)
        .map_err(|error| Error::UnreadableDisk(entry.name, error.to_string()))?;
    Ok(Some(disc.into_parts().0))
}
