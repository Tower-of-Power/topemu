// SPDX-License-Identifier: MPL-2.0
//! Starts a cartridge under an ordered chain of ROM overlay packs (ADR-0043
//! §4.4). The result is staged the way a patched image of the hacks browser
//! is: in memory, as its own game, with its own saves.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Source,
    pack::Pack,
    patch::{self, BaseImage},
    rom_overlay,
};
use top_runtime::config::Config;

use super::Staged;
use crate::{folders::Folders, load_error};

/// The image that a chain of overlays makes.
pub(crate) struct Overlaid {
    pub image: Vec<u8>,
    /// The packs' names, in the order they apply.
    pub title: String,
    pub source: Source,
    pub family: top_content::Family,
    pub card: Option<top_content::pce::Options>,
}

/// The unpatched cartridge that a chain stands on.
pub(crate) struct Base {
    /// The image that an overlay's `rom-sha1` names.
    pub image: Vec<u8>,
    source: Source,
    pub family: top_content::Family,
    card: Option<top_content::pce::Options>,
}

impl Base {
    /// # Errors
    /// Refuses what is not one ROM image.
    pub fn read(config: &Config, source: &Source) -> io::Result<Self> {
        if !super::is_single_rom(source) {
            return Err(io::Error::other(
                "An overlay of a ROM needs a cartridge image.",
            ));
        }
        let (bytes, source) = super::read(source)?;
        let key = crate::game_key(&bytes);
        let family = super::resolve(&source, &bytes, config, &key)
            .map_err(|error| io::Error::other(load_error::family_problem(error).summary))?
            .payload
            .family;
        let options = super::pce::card_options(config, &key);
        let BaseImage { bytes, card } =
            patch::base_image(Arc::new(bytes), family, options).map_err(io::Error::other)?;
        Ok(Self {
            image: Arc::unwrap_or_clone(bytes),
            source,
            family,
            card,
        })
    }
}

/// Apply one pack to the image beneath it.
///
/// # Errors
/// Every fault of the pack or of its place in the chain.
pub(crate) fn link(
    path: &Path,
    beneath: &[u8],
    family: top_content::Family,
) -> io::Result<(Vec<u8>, Pack)> {
    let mut pack = Pack::open(path).map_err(|errors| {
        let lines: Vec<_> = errors.iter().map(line).collect();
        io::Error::other(lines.join("\n"))
    })?;
    let image = rom_overlay::apply(&mut pack, beneath, family)
        .map_err(|error| io::Error::other(line(&error)))?;
    Ok((image, pack))
}

/// Apply `packs` in order to a cartridge. Nothing is written.
///
/// # Errors
/// Refuses what is not one ROM image, and every fault of a pack or of its
/// place in the chain. The base never stands in for a refused result.
pub(crate) fn apply(config: &Config, base: &Source, packs: &[PathBuf]) -> io::Result<Overlaid> {
    let Base {
        mut image,
        source,
        family,
        card,
    } = Base::read(config, base)?;
    let mut names = Vec::with_capacity(packs.len());
    for path in packs {
        let (result, pack) = link(path, &image, family)?;
        image = result;
        names.push(pack.manifest().name.clone());
    }
    Ok(Overlaid {
        image,
        title: names.join(" + "),
        source,
        family,
        card,
    })
}

fn line(error: &impl ToString) -> String {
    crate::pack::printable(&error.to_string())
}

/// Make the result ready to start under its own identity.
///
/// # Errors
/// Refuses what [`apply`] refuses, and a result that cannot start.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    base: &Path,
    packs: &[PathBuf],
) -> io::Result<Staged> {
    let Overlaid {
        image,
        title,
        source,
        family,
        card,
    } = apply(config, &Source::file(base), packs)?;
    let bytes = image.clone();
    let staged = match card {
        Some(card) => super::stage_pce_patched(config, folders, source, bytes, card, family),
        None => super::stage_bytes_traced(
            config,
            folders,
            source,
            bytes,
            None,
            &crate::load_trace::Trace::default(),
        ),
    };
    let mut staged = staged.map_err(|refusal| io::Error::other(refusal.problem.summary))?;
    staged.set_patch(title, image);
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{games_index::rom_sha1, load_error::tests::synthetic_cartridge};

    fn pack(folder: &Path, name: &str, base: &[u8], at: usize, byte: u8) -> PathBuf {
        let path = folder.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("data.bin"), [byte]).unwrap();
        fs::write(
            path.join("pack.toml"),
            format!(
                "format = 1\nkind = \"overlay\"\n[pack]\nid = \"{name}\"\nname = \"{name}\"\n\
                 version = \"1\"\n[[game]]\nrom-sha1 = \"{}\"\n[overlay]\nform = \"bytes\"\n\
                 [[bytes]]\nat = {at}\nfile = \"data.bin\"\n",
                rom_sha1(base)
            ),
        )
        .unwrap();
        path
    }

    #[test]
    fn overlay_chain_starts_as_its_own_game_and_leaves_the_base_alone() {
        let dir = tempfile::tempdir().unwrap();
        let base = synthetic_cartridge();
        let rom = dir.path().join("base.md");
        fs::write(&rom, &base).unwrap();
        let mut middle = base.clone();
        middle[0x170] = b'X';
        let mut result = middle.clone();
        result[0x171] = b'Y';
        let packs = [
            pack(dir.path(), "first", &base, 0x170, b'X'),
            pack(dir.path(), "second", &middle, 0x171, b'Y'),
        ];
        let folders = Folders::legacy(dir.path().join("data"));
        let config = Config::default();

        let original = super::super::stage(&config, &dir.path().join("data"), &rom).unwrap();
        let mut staged = stage(&config, &folders, &rom, &packs).unwrap();
        assert_eq!(staged.key, crate::game_key(&result));
        assert_eq!(staged.rom_sha1(), rom_sha1(&result));
        assert_eq!(staged.patch_title.as_deref(), Some("first + second"));
        assert_ne!(staged.files.save, original.files.save);
        assert_eq!(staged.take_patch_bytes().as_deref(), Some(&result));
        assert_eq!(fs::read(&rom).unwrap(), base);

        // In the other order the first link stands on the wrong ROM.
        let [first, second] = packs;
        let error = stage(&config, &folders, &rom, &[second, first])
            .err()
            .expect("the wrong order");
        assert!(error.to_string().starts_with("second: "), "{error}");
    }
}
