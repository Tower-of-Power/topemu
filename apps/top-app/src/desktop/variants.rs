// SPDX-License-Identifier: MPL-2.0
//! The games that overlay packs in the Packs folder make of a library game
//! (ADR-0043 §8.3). A variant starts the way a patched image of the ROM hacks
//! browser does: in memory, as its own game, with its own saves.

use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, TryRecvError},
    thread,
};

use sha1::{Digest as _, Sha1};
use top_content::Source;
use top_i18n::t;
use top_runtime::{
    config::Config,
    input::InputProvider,
    packs::{self, FoundPack},
};
use top_ui::game_list::{
    AddedPack, GameId, RefusedPack, SidebarFacts, SidebarVariant, VariantLink,
};

use super::{Desktop, hack_browser::Patched, patch_file::Applied};
use crate::{launch::overlay, pack::printable};

/// Bounds the work and the length of one game's list.
const MAX_VARIANTS: usize = 32;
/// Bounds the images in memory at once: one for each link.
const MAX_LINKS: usize = 8;
/// The errors shown of one refused pack.
const MAX_ERRORS: usize = 8;

/// The per-game option that holds the added packs, one path a line.
const OPTION: &str = "packs";

/// The packs the player added to a game from outside the Packs folder.
pub(super) fn added(config: &Config, key: &str) -> Vec<PathBuf> {
    super::mdplus::option(config, key, OPTION)
        .into_iter()
        .flat_map(str::lines)
        .map(PathBuf::from)
        .collect()
}

/// List every chain that begins at this game, each before those that continue
/// it. Reads the packs and the game's file.
pub(super) fn read(
    config: &Config,
    source: &Source,
    root: &Path,
    added: Vec<PathBuf>,
) -> SidebarFacts {
    let mut facts = SidebarFacts {
        accepts_packs: crate::launch::is_single_rom(source),
        ..SidebarFacts::default()
    };
    let mut scan = packs::scan(root).unwrap_or_else(|error| {
        facts.refused_packs.push(refused(root, &[error]));
        packs::PackScan::default()
    });
    for path in &added {
        scan.include(path.clone());
    }
    if facts.accepts_packs
        && scan.packs.iter().any(FoundPack::is_rom_overlay)
        && let Ok(base) = overlay::Base::read(config, source)
    {
        let sha1 = Sha1::digest(&base.image);
        let mut walk = Walk {
            packs: &scan.packs,
            family: base.family,
            base: format!("{sha1:x}"),
            found: Vec::new(),
        };
        walk.extend(&base.image, &[], &[sha1.into()]);
        facts.variants = walk.found;
    }
    for (path, errors) in &scan.refused {
        if !added.contains(path) {
            facts.refused_packs.push(refused(path, errors));
        }
    }
    facts.added_packs = added
        .into_iter()
        .map(|path| added_pack(path, &scan, &facts.variants))
        .collect();
    facts
}

fn added_pack(path: PathBuf, scan: &packs::PackScan, variants: &[SidebarVariant]) -> AddedPack {
    if let Some((_, errors)) = scan.refused.iter().find(|(refused, _)| *refused == path) {
        let RefusedPack { name, errors } = refused(&path, errors);
        return AddedPack {
            path,
            name,
            fault: Some(errors.join("\n")),
        };
    }
    let used = variants
        .iter()
        .flat_map(|variant| &variant.links)
        .any(|link| link.path == path);
    let name = scan
        .packs
        .iter()
        .find(|pack| pack.path == path)
        .map_or_else(
            || path.display().to_string(),
            |pack| pack.manifest.name.clone(),
        );
    AddedPack {
        path,
        name: printable(&name),
        fault: (!used).then(|| t!("library-pack-unused")),
    }
}

struct Walk<'a> {
    packs: &'a [FoundPack],
    family: top_content::Family,
    base: String,
    found: Vec<SidebarVariant>,
}

impl Walk<'_> {
    /// Add each pack that lists the last of `images`, and what follows it.
    fn extend(&mut self, image: &[u8], links: &[VariantLink], images: &[[u8; 20]]) {
        let Some(beneath) = images.last() else {
            return;
        };
        let packs = self.packs;
        for pack in packs.iter().filter(|pack| pack.overlays_rom(beneath)) {
            if self.found.len() == MAX_VARIANTS {
                return;
            }
            let applied = overlay::link(&pack.path, image, self.family);
            let mut links = links.to_vec();
            links.push(VariantLink {
                path: pack.path.clone(),
                name: printable(&pack.manifest.name),
                version: printable(&pack.manifest.version),
                digest: None,
            });
            match applied {
                Ok((image, mut opened)) => {
                    let sha1 = Sha1::digest(&image);
                    let result = format!("{sha1:x}");
                    let hash: [u8; 20] = sha1.into();
                    // A pack that undoes another leads back, not on.
                    if images.contains(&hash) {
                        continue;
                    }
                    if let Some(link) = links.last_mut() {
                        link.digest = opened.digest().ok().map(|digest| digest.to_string());
                    }
                    self.add(&links, Ok(result));
                    if links.len() < MAX_LINKS {
                        let images = [images, &[hash]].concat();
                        self.extend(&image, &links, &images);
                    }
                }
                Err(error) => self.add(&links, Err(error.to_string())),
            }
        }
    }

    fn add(&mut self, links: &[VariantLink], result: Result<String, String>) {
        self.found.push(SidebarVariant {
            base: self.base.clone(),
            links: links.to_vec(),
            result,
        });
    }
}

fn refused(path: &Path, errors: &[impl ToString]) -> RefusedPack {
    let name = path.file_name().unwrap_or(path.as_os_str());
    RefusedPack {
        name: printable(&name.to_string_lossy()),
        errors: errors
            .iter()
            .take(MAX_ERRORS)
            .map(|error| printable(&error.to_string()))
            .collect(),
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Start a variant the sidebar lists. Its packs are read and checked
    /// again. A refused one is reported, and the base never starts instead.
    pub(super) fn play_variant(&mut self, id: GameId, index: usize) -> io::Result<()> {
        let Some(packs) = self.library_data.details.variant(id, index) else {
            return Ok(());
        };
        let Some(source) = self.library.source_of(id).cloned() else {
            return Ok(());
        };
        let config = self.config.settings.clone();
        let wake = self.library_data.repaint.clone();
        let (send, receive) = mpsc::channel();
        thread::Builder::new()
            .name("overlay variant".into())
            .spawn(move || {
                let applied = overlay::apply(&config, &source, &packs).map(|game| {
                    Some(Applied {
                        key: crate::game_key(&game.image),
                        patched: Patched {
                            source: game.source,
                            title: printable(&game.title),
                            bytes: game.image,
                            content: game.content,
                            card: game.card.map(|card| (card, game.family)),
                        },
                        unchecked: false,
                    })
                });
                if send.send(applied).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })?;
        self.patch_file = Some(receive);
        Ok(())
    }

    pub(super) fn choose_pack(
        &mut self,
        id: GameId,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some(local) = self.library_data.local(id) else {
            return Ok(());
        };
        let (send, receive) = mpsc::channel();
        top_platform_sdl::choose_pack(window, move |choice| {
            let _ = send.send(choice);
        })?;
        self.pack_picker = Some((local.save_key.to_string(), receive));
        Ok(())
    }

    pub(super) fn poll_pack_picker(&mut self) -> bool {
        let Some((key, receive)) = &self.pack_picker else {
            return false;
        };
        let choice = match receive.try_recv() {
            Ok(choice) => choice,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Ok(None),
        };
        let key = key.clone();
        self.pack_picker = None;
        let added = match choice {
            Ok(Some(path)) => self.add_pack(&key, path),
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = added {
            self.report(error);
        }
        true
    }

    /// Remember a pack for a game: a zip, or the folder of a `pack.toml`.
    pub(super) fn add_pack(&mut self, key: &str, mut path: PathBuf) -> io::Result<()> {
        if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))
        {
            path.pop();
        }
        if path.to_str().is_none_or(|path| path.contains(['\n', '\r'])) {
            return Err(io::Error::other(t!("library-pack-bad-path")));
        }
        let mut packs = added(&self.config.settings, key);
        if !packs.contains(&path) {
            packs.push(path);
        }
        self.save_packs(key, &packs)
    }

    pub(super) fn remove_pack(&mut self, id: GameId, index: usize) -> io::Result<()> {
        let Some(path) = self.library_data.details.added_pack(id, index) else {
            return Ok(());
        };
        let Some(local) = self.library_data.local(id) else {
            return Ok(());
        };
        let mut packs = added(&self.config.settings, &local.save_key);
        packs.retain(|pack| *pack != path);
        self.save_packs(&local.save_key, &packs)
    }

    fn save_packs(&mut self, key: &str, packs: &[PathBuf]) -> io::Result<()> {
        let lines: Vec<_> = packs.iter().filter_map(|path| path.to_str()).collect();
        let value = lines.join("\n");
        self.save_mdplus_option(key, OPTION, (!value.is_empty()).then_some(value.as_str()))?;
        self.invalidate_library_details();
        Ok(())
    }
}
