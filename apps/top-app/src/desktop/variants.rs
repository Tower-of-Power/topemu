// SPDX-License-Identifier: MPL-2.0
//! The games that overlay packs in the Packs folder make of a library game
//! (ADR-0043 §8.3). A variant starts the way a patched image of the ROM hacks
//! browser does: in memory, as its own game, with its own saves.

use std::{io, path::Path, sync::mpsc, thread};

use sha1::{Digest as _, Sha1};
use top_content::Source;
use top_runtime::{
    config::Config,
    input::InputProvider,
    packs::{self, FoundPack},
};
use top_ui::game_list::{GameId, RefusedPack, SidebarFacts, SidebarVariant, VariantLink};

use super::{Desktop, hack_browser::Patched, patch_file::Applied};
use crate::{launch::overlay, pack::printable};

/// Bounds the work and the length of one game's list.
const MAX_VARIANTS: usize = 32;
/// Bounds the images in memory at once: one for each link.
const MAX_LINKS: usize = 8;
/// The errors shown of one refused pack.
const MAX_ERRORS: usize = 8;

/// List every chain that begins at this game, each before those that continue
/// it. Reads the packs and the game's file.
pub(super) fn read(config: &Config, source: &Source, root: &Path) -> SidebarFacts {
    let scan = match packs::scan(root) {
        Ok(scan) => scan,
        Err(error) => {
            return SidebarFacts {
                refused_packs: vec![refused(root, &[error])],
                ..SidebarFacts::default()
            };
        }
    };
    let mut facts = SidebarFacts {
        refused_packs: scan
            .refused
            .iter()
            .map(|(path, errors)| refused(path, errors))
            .collect(),
        ..SidebarFacts::default()
    };
    if scan.packs.iter().any(FoundPack::is_rom_overlay)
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
    facts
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
}
