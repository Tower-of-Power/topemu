// SPDX-License-Identifier: MPL-2.0
//! The game of a GD-ROM set, as the media board keeps it in its memory. The
//! layout of the disc and the cipher are in
//! [`top_core::arcade::drivers::naomi::retained`].

use super::{Error, Resolved};
use crate::disc::GdSectors;
use std::sync::Arc;
use top_core::arcade::{
    ChdKind, DriverRegistry,
    drivers::naomi::retained,
    romset::naomi::{GD_DISK, SECURITY_PIC},
};

/// Read and decrypt the game of a set with a GD-ROM. `None` for a set without
/// one. This reads the whole game, so call it only to start the set.
///
/// # Errors
/// A set without its PIC, a disc that cannot be read, or a disc that does not
/// have the file that the PIC names.
pub fn contents(registry: &DriverRegistry, set: &Resolved) -> Result<Option<Arc<[u8]>>, Error> {
    let layout = registry.resolve(set.game.set)?;
    // The disc region is common to all boards, and some have a CD-ROM there.
    let gd = layout
        .disks
        .iter()
        .find(|entry| entry.region == GD_DISK && entry.kind == ChdKind::GdRom);
    let Some(entry) = gd else {
        return Ok(None);
    };
    let unreadable = |reason: String| Error::UnreadableDisk(entry.name, reason);
    let path = set
        .disks
        .iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem == entry.name))
        .ok_or(Error::MissingDisk(entry.name))?;
    let pic = set
        .members
        .iter()
        .find(|(index, _)| {
            let load = layout.loads().get(*index);
            load.is_some_and(|load| load.entry.region == SECURITY_PIC)
        })
        .map(|(_, bytes)| bytes)
        .ok_or_else(|| unreadable("no security PIC".into()))?;
    let disc = GdSectors::open(path).map_err(|e| unreadable(e.to_string()))?;
    let game = retained::image(pic, |lba| disc.read(lba)).map_err(|error| {
        unreadable(match error {
            retained::Error::Read(error) => error.to_string(),
            retained::Error::Pic => "the security PIC is for another disc layout".into(),
            retained::Error::Volume => "no volume in the high density area".into(),
            retained::Error::File => "the file that the security PIC names is absent".into(),
            retained::Error::Size => "the game does not fit in the DIMM memory".into(),
        })
    })?;
    Ok(Some(game.into()))
}
