// SPDX-License-Identifier: MPL-2.0
use super::{Desktop, Pending, input};
use std::{io, path::PathBuf};
use top_runtime::Command;
use top_ui::game_list::GameId;

pub(super) type Choice = (GameId, bool, io::Result<Option<PathBuf>>);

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
            let _ = send.send((id, export, path));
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
            if crate::launch::tdo::game_key(&game.key) {
                top_platform_sdl::choose_export(window, "3do-working.nvram", "nvram", finished)
            } else {
                top_platform_sdl::choose_export(window, &name, "brm", finished)
            }
        } else {
            top_platform_sdl::choose_firmware(window, finished)
        }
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
            let tag = game.core.send(Command::ExportCdBram)?;
            let pending = if tdo {
                Pending::ExportTdoNvram(path)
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

fn same_destination(path: &std::path::Path, profile: &std::path::Path) -> bool {
    path.file_name() == profile.file_name()
        && path.parent().and_then(|dir| dir.canonicalize().ok())
            == profile.parent().and_then(|dir| dir.canonicalize().ok())
}
