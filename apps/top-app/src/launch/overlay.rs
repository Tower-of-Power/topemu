// SPDX-License-Identifier: MPL-2.0
//! Starts a game under an ordered chain of overlay packs (ADR-0043 §4).
//!
//! A cartridge (§4.4) is staged the way a patched image of the hacks browser
//! is: in memory, as its own game, with its own saves. A disc (§4.1) goes
//! through the launch every disc takes, with the result in place of the image,
//! so its system, its settings and its states follow the result.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    DiscIdentification, ImportOptions, Source,
    pack::Pack,
    patch::{self, BaseImage},
    rom_overlay,
};
use top_host_api::{patch_entry, wire::Entry};
use top_runtime::config::Config;

use super::{Staged, ngcd};
use crate::{folders::Folders, load_error};

/// The image that a chain of overlays makes.
pub(crate) struct Overlaid {
    pub image: Vec<u8>,
    /// A row of the active-entry list for each pack (ADR-0042 §2.4). Each
    /// starts from the result of the row before.
    pub content: Vec<Entry>,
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
    let mut pack = crate::pack::open(path)?;
    let image = rom_overlay::apply(&mut pack, beneath, family).map_err(|error| {
        io::Error::other(crate::pack::printable(&crate::patch_text::overlay(&error)))
    })?;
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
    let mut content = Vec::with_capacity(packs.len());
    let mut beneath = super::sha256(&image);
    for path in packs {
        let (result, mut pack) = link(path, &image, family)?;
        image = result;
        let digest = pack
            .digest()
            .map_err(|error| io::Error::other(crate::pack::printable(&error.to_string())))?;
        let result = super::sha256(&image);
        let manifest = pack.manifest();
        content.push(Entry {
            value: format!("{} {}", manifest.id, manifest.version),
            ..patch_entry(content.len(), vec![beneath, digest.0, result])
        });
        beneath = result;
        names.push(manifest.name.clone());
    }
    Ok(Overlaid {
        image,
        content,
        title: names.join(" + "),
        source,
        family,
        card,
    })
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
    if ngcd::disc_extension(base) || crate::disc_target::is_playlist(base) {
        return stage_disc(config, folders, base, packs);
    }
    let Overlaid {
        image,
        content,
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
    staged.set_patch(title, image, content);
    Ok(staged)
}

/// Lay the packs over the selected disc of a set. The other discs stay as
/// they are.
fn stage_disc(
    config: &Config,
    folders: &Folders,
    base: &Path,
    packs: &[PathBuf],
) -> io::Result<Staged> {
    let (disc, title) = overlaid_disc(config, folders, base, packs)?;
    let evidence = &disc.probe.evidence;
    let family = match evidence.identification {
        DiscIdentification::Identified(family) => family,
        DiscIdentification::Ambiguous { candidates } => {
            return Err(io::Error::other(super::ambiguous_disc_summary(candidates)));
        }
        _ => {
            return Err(io::Error::other(
                "This disc has no recognized console boot signature.",
            ));
        }
    };
    let mut staged = super::stage_selected_disc(
        config,
        folders,
        &Source::file(base),
        Some(disc),
        family,
        &crate::load_trace::Trace::default(),
    )
    .map_err(|refusal| io::Error::other(refusal.problem.summary))?;
    // Marks it as changed content; a disc keeps no image beside the title.
    staged.patch_title = Some(title);
    Ok(staged)
}

/// The result, identified as the disc it now is, and the packs' names.
fn overlaid_disc(
    config: &Config,
    folders: &Folders,
    base: &Path,
    packs: &[PathBuf],
) -> io::Result<(ngcd::Candidate, String)> {
    let path = if crate::disc_target::is_playlist(base) {
        let (mut paths, selected) = top_runtime::mdcd::disc_set_selection(base)?;
        paths.swap_remove(selected)
    } else {
        top_runtime::mdcd::disc_image_path(base)?
    };
    let options = ImportOptions::new();
    let streaming = ngcd::launch_options(folders, config);
    let mut packs = packs
        .iter()
        .map(|pack| crate::pack::open(pack))
        .collect::<io::Result<Vec<_>>>()?;
    let names: Vec<_> = packs
        .iter()
        .map(|pack| pack.manifest().name.clone())
        .collect();
    let disc = top_content::stream_disc(&path, &options, &streaming).map_err(io::Error::other)?;
    let disc = top_content::overlay_disc(disc, &mut packs, &options, &streaming)
        .map_err(|error| io::Error::other(crate::pack::printable(&error.to_string())))?;
    let probe =
        ngcd::Inspected::opened(&path, disc, streaming.preload).map_err(io::Error::other)?;
    Ok((ngcd::Candidate { path, probe }, names.join(" + ")))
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
        let row = |index: usize, value: &str, beneath, result| Entry {
            value: value.into(),
            ..patch_entry(
                index,
                vec![
                    super::super::sha256(beneath),
                    crate::pack::open(&packs[index])
                        .unwrap()
                        .digest()
                        .unwrap()
                        .0,
                    super::super::sha256(result),
                ],
            )
        };
        assert_eq!(
            staged.content,
            [
                row(0, "first 1", &base, &middle),
                row(1, "second 1", &middle, &result),
            ]
        );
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

    /// The base carries no boot signature. The first sector the pack puts in
    /// its place does, so the system can only come from the result.
    #[test]
    fn overlaid_disc_is_identified_and_opened_as_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().join("data"));
        let config = Config::default();
        let streaming = ngcd::stream_options(&folders, &config);
        let probe = |name: &str, image: &[u8]| {
            let path = dir.path().join(name);
            fs::write(&path, image).unwrap();
            let probe = ngcd::probe(&path, &ImportOptions::new(), &streaming).unwrap();
            (path, probe)
        };
        let mut image = [0; 2 * 2048];
        let (base, plain) = probe("base.iso", &image);
        image[..14].copy_from_slice(b"SEGADISCSYSTEM");
        let (_, mastered) = probe("mastered.iso", &image);
        let sega = DiscIdentification::Identified(top_content::DiscFamily::Sega);
        assert_ne!(plain.evidence.identification, sega);

        let pack = dir.path().join("pack");
        fs::create_dir(&pack).unwrap();
        fs::write(pack.join("boot.bin"), &image[..2048]).unwrap();
        let write = |disc: &str| {
            fs::write(
                pack.join("pack.toml"),
                format!(
                    "format = 1\nkind = \"overlay\"\n[pack]\nid = \"boot\"\nname = \"Boot\"\n\
                     version = \"1\"\n[[game]]\ndisc = \"{disc}\"\n[overlay]\n\
                     form = \"sectors\"\n[[sectors]]\nlba = 0\nmode = \"mode1\"\n\
                     file = \"boot.bin\"\n"
                ),
            )
            .unwrap();
        };
        write(&crate::pack::identity(&plain.disc));
        let packs = [pack.clone()];
        let (disc, title) = overlaid_disc(&config, &folders, &base, &packs).unwrap();
        assert_eq!(title, "Boot");
        assert_eq!(disc.probe.evidence.identification, sega);
        let opened = disc.open(&streaming).unwrap();
        assert_eq!(opened.probe.key(), mastered.key());

        // A refused pack starts nothing, not even the base.
        write(&crate::pack::identity(&mastered.disc));
        let error = stage(&config, &folders, &base, &packs)
            .err()
            .expect("another disc's pack");
        assert!(error.to_string().starts_with("Boot: "), "{error}");
    }

    #[test]
    fn overlaid_disc_starts_as_the_result_without_the_base_achievements() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().join("data"));
        let mut config = Config::default();
        let bios = dir.path().join("bios.bin");
        fs::write(&bios, crate::launch::no_disc_tests::stand_in()).unwrap();
        crate::bios::set_path(&mut config, "mega_cd_usa", bios.to_str());
        let write = |name: &str, image: &[u8]| {
            let path = dir.path().join(name);
            fs::write(&path, image).unwrap();
            path
        };
        let mut image = [0; 2 * 2048];
        image[..14].copy_from_slice(b"SEGADISCSYSTEM");
        let base = write("base.iso", &image);
        image[2048..].fill(7);
        let mastered = write("mastered.iso", &image);
        let disc = top_content::import_cooked_iso(&fs::read(&base).unwrap()).unwrap();
        let pack = dir.path().join("pack");
        fs::create_dir(&pack).unwrap();
        fs::write(pack.join("data.bin"), [7; 2048]).unwrap();
        fs::write(
            pack.join("pack.toml"),
            format!(
                "format = 1\nkind = \"overlay\"\n[pack]\nid = \"data\"\nname = \"Data\"\n\
                 version = \"1\"\n[[game]]\ndisc = \"{}\"\n[overlay]\nform = \"sectors\"\n\
                 [[sectors]]\nlba = 1\nmode = \"mode1\"\nfile = \"data.bin\"\n",
                crate::pack::identity(&disc)
            ),
        )
        .unwrap();

        let plain = |path: &Path| {
            super::super::stage_game(&config, &folders, &Source::file(path), None).unwrap()
        };
        let overlaid = stage(&config, &folders, &base, &[pack]).unwrap();
        assert_eq!(overlaid.patch_title.as_deref(), Some("Data"));
        assert_eq!(overlaid.key, plain(&mastered).key);
        assert_ne!(overlaid.key, plain(&base).key);
        assert!(plain(&base).achievement_media().is_some());
        assert!(overlaid.achievement_media().is_none());
    }
}
