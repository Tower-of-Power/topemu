// SPDX-License-Identifier: MPL-2.0
//! File adapter for boards with one required ROM per settings slot (ADR-0091).
//! Keep explicit choices separate even when two slots point at the same file.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

use crate::start::{FirmwareError, FirmwareFault};
use top_content::Family;
use top_content::firmware::{
    Slot,
    catalogue::{Choice, Inventory, Measured, Set, read_verified, resolve},
    identity::local_first,
    images,
};

#[derive(Debug)]
pub(crate) enum Error {
    Catalogue(FirmwareError),
    Read(Slot, String),
}

#[derive(Debug)]
pub(crate) struct File {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub revision: &'static str,
    pub sha1: [u8; 20],
}

/// These boards keep the same slots in every revision. An absent default
/// directory is an empty inventory on first use. Other scan errors propagate.
pub(crate) fn load(
    family: Family,
    rows: &[Set],
    slots: &[Slot],
    folder: &Path,
    explicit: impl Fn(Slot) -> Option<PathBuf>,
) -> Result<Vec<File>, Error> {
    let mut inventory = Inventory::default();
    let mut chosen = BTreeMap::new();
    let read = |slot, error: io::Error| Error::Read(slot, error.kind().to_string());
    for &slot in slots {
        if let Some(path) = explicit(slot) {
            let (bytes, size) =
                images::read(&path, images::MAX_MEMBER_BYTES).map_err(|error| read(slot, error))?;
            if bytes.len() as u64 != size {
                return Err(Error::Read(slot, "Incomplete or oversized image".into()));
            }
            inventory.assign(slot.key(), Measured::file(&bytes));
            chosen.insert(slot.key(), (path, bytes));
        }
    }
    let find = || {
        let mut inventory = inventory.clone();
        let paths = if chosen.len() == slots.len() {
            BTreeMap::new()
        } else {
            match inventory.scan(folder, rows) {
                Ok(paths) => paths,
                Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
                Err(error) => return Err(read(slots[0], error)),
            }
        };
        let resolved = resolve(rows, rows[0].target, Choice::Automatic, &inventory);
        let resolved = resolved.map_err(|diagnostic| {
            Error::Catalogue(FirmwareError {
                family,
                fault: FirmwareFault::Catalogue(diagnostic),
            })
        })?;
        Ok((paths, resolved))
    };
    let (paths, resolved) = local_first(find, Result::is_ok)?;
    if !resolved
        .present
        .iter()
        .map(|part| part.role.key)
        .eq(slots.iter().map(|slot| slot.key()))
    {
        return Err(Error::Read(
            slots[0],
            "Unexpected firmware slot order".into(),
        ));
    }
    let revision = resolved.set.revision;
    resolved
        .present
        .into_iter()
        .zip(slots)
        .map(|(part, &slot)| {
            let (path, bytes) = if let Some(file) = chosen.remove(part.role.key) {
                file
            } else {
                let path = &paths[&part.image];
                let bytes = read_verified(path, part.image).map_err(|error| read(slot, error))?;
                (path.clone(), bytes)
            };
            Ok(File {
                path,
                bytes,
                revision,
                sha1: part.image.sha1,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use top_content::firmware::{catalogue::Cause, channelf, n64, odyssey2, psx};
    use top_core::{
        channelf::Model, n64::Standard, odyssey2::Model as OdysseyModel, psx::ConsoleRegion,
    };

    use super::*;

    #[test]
    fn board_files_keep_slot_order_bytes_and_explicit_paths() {
        let cases = [
            (Family::Channelf, channelf::sets(Model::FirstPal).remove(0)),
            (Family::Psx, psx::sets(ConsoleRegion::Europe).remove(0)),
            (
                Family::Odyssey2,
                odyssey2::set(OdysseyModel::Odyssey2, true),
            ),
            (Family::N64, n64::set(Standard::Mpal)),
        ];
        for (family, mut row) in cases {
            let dir = tempfile::tempdir().unwrap();
            let mut slots = Vec::new();
            for role in &mut row.roles {
                let slot = Slot::ALL
                    .iter()
                    .find(|slot| slot.key() == role.key)
                    .unwrap();
                slots.push(*slot);
                let bytes = role.key.as_bytes();
                role.accepted = vec![Measured::file(bytes).image()];
                std::fs::write(dir.path().join(role.key), bytes).unwrap();
            }
            let chosen = dir.path().join("private.bin");
            std::fs::write(&chosen, slots[0].key()).unwrap();
            let rows = [row];
            let launch = || {
                load(family, &rows, &slots, dir.path(), |slot| {
                    (slot == slots[0]).then(|| chosen.clone())
                })
            };
            let files = launch().unwrap();
            assert_eq!(files.len(), slots.len());
            assert_eq!(files[0].path, chosen);
            for (file, slot) in files.iter().zip(&slots) {
                assert_eq!(file.bytes, slot.key().as_bytes());
                assert_eq!(file.revision, rows[0].revision);
                assert_eq!(file.sha1, Measured::file(&file.bytes).image().sha1);
            }
            // Discovery still holds the right file. A bad choice must win.
            std::fs::write(&chosen, b"wrong").unwrap();
            let Error::Catalogue(error) = launch().unwrap_err() else {
                panic!("expected a catalogue fault");
            };
            assert_eq!(error.family, family);
            let FirmwareFault::Catalogue(diagnostic) = error.fault else {
                panic!("expected a catalogue diagnostic");
            };
            assert!(matches!(diagnostic.cause, Cause::Mismatch { .. }));
            assert_eq!(diagnostic.key(), slots[0].key());
        }
    }
}
