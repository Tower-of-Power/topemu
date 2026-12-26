// SPDX-License-Identifier: MPL-2.0
//! Bridge to the existing Neo Geo importer for explicit cabinet launches.
use super::Error;
use crate::{
    firmware::neogeo::{self as fw, Role, Row},
    neogeo::{self, Collection, Importer, MemberStore, ZipStore, inventory, recipe},
};
use std::{io, path::Path};

pub struct Set {
    pub cartridge: neogeo::Cartridge,
    pub firmware: fw::Inputs,
}

/// Decline an unrelated ZIP. Once identified, keep the importer's diagnosis.
///
/// # Errors
/// A recognized game cannot be built or its MVS firmware is missing.
pub fn load(path: &Path, firmware: &Path, selection: Option<&str>) -> Result<Option<Set>, Error> {
    if !super::extension(path, "zip") {
        return Ok(None);
    }
    let cat = recipe::builtin().map_err(io::Error::other)?;
    let mut loader = Importer::new(cat).with_devices(neogeo::SUPPORTED_DEVICES);
    if let Ok(inv) = inventory::builtin() {
        loader = loader.with_inventory(inv);
    }
    let store = ZipStore::open(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut collection = Collection::new(&name, &store);
    let Ok(found) = loader.identify(selection, &collection) else {
        return Ok(None);
    };
    let board = found.recipe.board.to_ascii_lowercase();
    if board == "aes" || board.contains("aes-only") {
        return Err(Error::UnknownSet(found.recipe.set.clone()));
    }
    let root = path.parent().unwrap_or(Path::new(""));
    let parent = found
        .recipe
        .parent
        .as_ref()
        .map(|name| root.join(format!("{name}.zip")))
        .filter(|p| p != path && p.is_file())
        .map(|p| ZipStore::open(&p))
        .transpose()?;
    if let Some(parent) = &parent {
        collection =
            collection.with_parent(found.recipe.parent.as_deref().unwrap_or_default(), parent);
    }
    let (bios, inputs) = cabinet_firmware(root, firmware)?;
    collection = collection.with_bios("neogeo.zip", &bios);
    let imported = loader
        .import_set(selection, &collection)
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(Some(Set {
        cartridge: imported.cartridge,
        firmware: inputs,
    }))
}

fn cabinet_firmware(root: &Path, firmware: &Path) -> Result<(ZipStore, fw::Inputs), Error> {
    let mut missing = "neogeo.zip";
    for folder in std::iter::once(root)
        .chain((firmware != root && !firmware.as_os_str().is_empty()).then_some(firmware))
    {
        let path = folder.join("neogeo.zip");
        if !path.is_file() {
            continue;
        }
        let store = ZipStore::open(&path)?;
        let inputs = images(&store)?;
        missing = match (&inputs.bios, &inputs.sm1, &inputs.sfix, &inputs.l0) {
            (None, ..) => "MVS BIOS",
            (_, None, ..) => "sm1.sm1",
            (_, _, None, _) => "sfix.sfix",
            (_, _, _, None) => "000-lo.lo",
            _ => return Ok((store, inputs)),
        };
    }
    Err(Error::Rom(super::RomError::Missing(missing)))
}

fn images(store: &dyn MemberStore) -> io::Result<fw::Inputs> {
    let mut inputs = fw::Inputs::default();
    let mut priority = usize::MAX;
    for (i, entry) in store.entries().iter().enumerate() {
        if !Role::ALL
            .iter()
            .any(|r| r.stored_lengths().iter().any(|&n| n as u64 == entry.size))
        {
            continue;
        }
        let data = store.read(i)?;
        let Some(image) = fw::inspect_bytes(&data).filter(|e| e.accepted_by(Row::Mvs)) else {
            continue;
        };
        match image.role {
            Role::Bios => {
                // Prefer a stock BIOS in catalogue order, independent of ZIP order.
                let rank = fw::CATALOG
                    .iter()
                    .position(|e| e.sha1 == image.sha1)
                    .unwrap_or(fw::CATALOG.len())
                    + if image.class == fw::Class::Stock {
                        0
                    } else {
                        fw::CATALOG.len()
                    };
                if rank < priority {
                    priority = rank;
                    inputs.bios = Some(data);
                }
            }
            Role::Sm1 => inputs.sm1 = Some(data),
            Role::Sfix => inputs.sfix = Some(data),
            Role::L0 => inputs.l0 = Some(data),
        }
    }
    Ok(inputs)
}
