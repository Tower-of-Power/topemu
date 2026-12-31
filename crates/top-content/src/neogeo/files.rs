// SPDX-License-Identifier: MPL-2.0
//! A cartridge from the user's folders: the file itself and the archives that
//! an incomplete set needs.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use super::{
    Collection, DirStore, Imported, Importer, MAX_IMAGE_BYTES, SUPPORTED_DEVICES, ZipStore,
    inventory, neo_format::HEADER_BYTES, recipe,
};

/// Import the cartridge in the file at `path`: a prepared image, a `.neo` file
/// or the zip of a set.
///
/// A zip may leave out what other archives hold. The archive of its parent set
/// is looked for next to it. The BIOS archive is `neogeo.zip` in `bios_dir`, or
/// the loose files of that folder when there is none.
///
/// # Errors
/// The file cannot be read, is too large, or is no cartridge that the
/// [`Importer`] accepts. The text says which.
pub fn import_path(path: &Path, bios_dir: &Path) -> io::Result<Imported> {
    let catalogue = recipe::builtin().map_err(io::Error::other)?;
    let mut importer = Importer::new(catalogue).with_devices(SUPPORTED_DEVICES);
    if let Ok(inventory) = inventory::builtin() {
        importer = importer.with_inventory(inventory);
    }
    let zip = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
    if zip {
        return import_archive(&importer, path, bios_dir);
    }
    let limit = MAX_IMAGE_BYTES + HEADER_BYTES as u64;
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(format!(
            "the file is larger than any Neo Geo cartridge ({limit} bytes)"
        )));
    }
    importer
        .import_file(&bytes)
        .map_err(|error| io::Error::other(error.to_string()))
}

fn import_archive(importer: &Importer<'_>, path: &Path, bios_dir: &Path) -> io::Result<Imported> {
    let set = ZipStore::open(path)?;
    let bios_archive = ZipStore::open(&bios_dir.join("neogeo.zip")).ok();
    let bios_folder = match bios_archive {
        Some(_) => None,
        None => DirStore::open(bios_dir).ok(),
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut collection = Collection::new(&name, &set);
    if let Some(archive) = &bios_archive {
        collection = collection.with_bios("neogeo.zip", archive);
    } else if let Some(folder) = &bios_folder {
        collection = collection.with_bios("bios", folder);
    }
    let parent = importer.identify(None, &collection).ok().and_then(|found| {
        let name = format!("{}.zip", found.recipe.parent.as_ref()?);
        let archive = ZipStore::open(&path.with_file_name(&name)).ok()?;
        Some((name, archive))
    });
    if let Some((name, archive)) = &parent {
        collection = collection.with_parent(name, archive);
    }
    importer
        .import_set(None, &collection)
        .map_err(|error| io::Error::other(error.to_string()))
}
