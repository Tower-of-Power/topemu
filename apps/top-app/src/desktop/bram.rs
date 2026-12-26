// SPDX-License-Identifier: MPL-2.0
use super::{Desktop, Pending, Running, input};
use std::{io, path::PathBuf};
use top_runtime::Command;
use top_session::{PcfxSaveStore, pcfx_backup_filename};
use top_ui::{game_list::GameId, shell::DiscKind};

/// The game, whether to export, whether it is the PC-FX card, and the file.
pub(super) type Choice = (GameId, bool, bool, io::Result<Option<PathBuf>>);

fn has_pcfx_card(game: &Running) -> bool {
    game.cd
        .as_ref()
        .is_some_and(|cd| cd.reading.kind == DiscKind::PcFx { fxbmp: true })
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn choose_bram(
        &mut self,
        export: bool,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some(game) = self.game.as_ref().filter(|game| {
            game.cd
                .as_ref()
                .is_some_and(|cd| cd.reading.kind != top_ui::shell::DiscKind::Fds)
        }) else {
            return Ok(());
        };
        let id = game.id;
        let send = self.bram_choices.0.clone();
        let finished = move |path| {
            let _ = send.send((id, export, false, path));
        };
        if export {
            let name = game.core.media.map_or_else(
                || {
                    game.files
                        .save
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                },
                |media| media.bios.region.bram_filename().into(),
            );
            if game.family == top_content::Family::Pcfx {
                let name = pcfx_backup_filename(PcfxSaveStore::Internal);
                top_platform_sdl::choose_export(window, name, "bkp", finished)
            } else if crate::launch::tdo::game_key(&game.key) {
                top_platform_sdl::choose_export(window, "3do-working.nvram", "nvram", finished)
            } else {
                top_platform_sdl::choose_export(window, &name, "brm", finished)
            }
        } else {
            top_platform_sdl::choose_firmware(window, finished)
        }
    }

    /// Ask where to write a copy of the fitted FX-BMP card.
    pub(super) fn choose_pcfx_card(&mut self, window: &top_platform_sdl::Window) -> io::Result<()> {
        let Some(game) = self.game.as_ref().filter(|game| has_pcfx_card(game)) else {
            return Ok(());
        };
        let id = game.id;
        let send = self.bram_choices.0.clone();
        let name = pcfx_backup_filename(PcfxSaveStore::FxBmp);
        top_platform_sdl::choose_export(window, name, "bkp", move |path| {
            let _ = send.send((id, true, true, path));
        })
    }

    pub(super) fn pcfx_card_choice(&mut self, id: GameId, path: PathBuf) -> io::Result<()> {
        let Some(game) = self
            .game
            .as_mut()
            .filter(|game| game.id == id && has_pcfx_card(game))
        else {
            return Ok(());
        };
        refuse_live_backup(&path, &game.files.save, self.bridge.locale())?;
        let tag = game.core.send(Command::ExportPcfxCard)?;
        game.pending
            .insert(tag, Pending::ExportPcfx(path, PcfxSaveStore::FxBmp));
        Ok(())
    }

    pub(super) fn bram_choice(
        &mut self,
        id: GameId,
        export: bool,
        path: PathBuf,
    ) -> io::Result<()> {
        let Some(game) = self.game.as_mut().filter(|game| {
            game.id == id
                && game
                    .cd
                    .as_ref()
                    .is_some_and(|cd| cd.reading.kind != top_ui::shell::DiscKind::Fds)
        }) else {
            return Ok(());
        };
        if export {
            let tdo = crate::launch::tdo::game_key(&game.key);
            if tdo && same_destination(&path, &game.files.save) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    top_i18n::t!("tdo-nvram-export-profile"),
                ));
            }
            if game.family == top_content::Family::Pcfx {
                refuse_live_backup(&path, &game.files.save, self.bridge.locale())?;
            }
            let tag = game.core.send(Command::ExportCdBram)?;
            let pending = if tdo {
                Pending::ExportTdoNvram(path)
            } else if game.family == top_content::Family::Pcfx {
                Pending::ExportPcfx(path, PcfxSaveStore::Internal)
            } else {
                Pending::ExportBram(path)
            };
            game.pending.insert(tag, pending);
        } else {
            let image = top_runtime::mdcd::NoDiscMedia::check_bram(&path)?
                .ok_or(io::ErrorKind::NotFound)?;
            game.core.send(Command::ImportCdBram(image))?;
        }
        Ok(())
    }
}

/// An export never replaces either live PC-FX store.
fn refuse_live_backup(
    path: &std::path::Path,
    internal: &std::path::Path,
    locale: &top_i18n::LocaleSnapshot,
) -> io::Result<()> {
    if PcfxSaveStore::ALL
        .into_iter()
        .any(|store| same_destination(path, &internal.with_file_name(pcfx_backup_filename(store))))
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            top_i18n::t!(locale => "pcfx-export-live"),
        ));
    }
    Ok(())
}

fn same_destination(path: &std::path::Path, profile: &std::path::Path) -> bool {
    path.file_name() == profile.file_name()
        && path.parent().and_then(|dir| dir.canonicalize().ok())
            == profile.parent().and_then(|dir| dir.canonicalize().ok())
}
